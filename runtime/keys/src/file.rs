//! `~/.xloom/keys`，其他组在 `~/.xloom/groups/组/keys`。文件权限 600，目录权限 700。
use super::{Entry, Secret};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const TITLE: &str =
    "# Keys kept by the X host. Change them with `xhost key`, and do not show them to others\n";

pub(super) struct Store {
    base: PathBuf,
    dir: PathBuf,
}

struct Row<'a> {
    name: &'a str,
    to: &'a str,
    key: &'a str,
}

impl Store {
    pub(super) fn open(group: &str) -> Result<Self, String> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or("cannot find the home directory: HOME must be an absolute path")?;
        let base = home.join(".xloom");
        let dir = if group == super::DEFAULT {
            base.clone()
        } else {
            base.join("groups").join(group)
        };
        Ok(Self { base, dir })
    }
    // 和 IDE 共用 .xloom。逐层检查，不跟随符号链接，也不改变已有目录的权限。
    fn directories(&self, create: bool) -> Result<(), String> {
        let mut dirs = Vec::new();
        for path in self.dir.ancestors() {
            dirs.push(path);
            if path == self.base {
                break;
            }
        }
        for path in dirs.into_iter().rev() {
            if create {
                match fs::DirBuilder::new().mode(0o700).create(path) {
                    Err(e) if e.kind() != ErrorKind::AlreadyExists => {
                        return Err(format!("cannot create {}: {e}", path.display()));
                    }
                    _ => {}
                }
            }
            let meta = fs::symlink_metadata(path);
            match &meta {
                Err(e) if !create && e.kind() == ErrorKind::NotFound => return Ok(()),
                Ok(m) if !m.is_dir() => {
                    return Err(format!("{} must be a regular directory", path.display()))
                }
                _ => private(path, &meta, 0o022, "700")?,
            }
        }
        Ok(())
    }
    fn file(&self) -> PathBuf {
        self.dir.join("keys")
    }
    /// 读出全部内容。文件不存在时为空，别人能读写时拒绝。
    fn read(&self) -> Result<Zeroizing<String>, String> {
        self.directories(false)?;
        let path = self.file();
        let mut text = Zeroizing::new(String::new());
        let open = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path);
        let mut file = match open {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(text),
            Err(e) => return Err(format!("cannot open {}: {e}", path.display())),
        };
        private(&path, &file.metadata(), 0o077, "600")?;
        file.read_to_string(&mut text)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Ok(text)
    }
    fn rows<'a>(&self, text: &'a str) -> Result<Vec<Row<'a>>, String> {
        let lines = text.lines().enumerate();
        lines
            .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
            .map(|(i, l)| {
                let mut parts = l.split('\t');
                let row = (parts.next(), parts.next(), parts.next(), parts.next());
                match row {
                    (Some(name), Some(to), Some(key), None) => Ok(Row { name, to, key }),
                    _ => Err(format!(
                        "{}, line {} is invalid",
                        self.file().display(),
                        i + 1
                    )),
                }
            })
            .collect()
    }
    /// 改动以前先锁住，几个程序同时改也不会互相覆盖。先写到旁边再改名，断电不会留下半份。
    fn change<T>(
        &self,
        edit: impl for<'a> FnOnce(&mut Vec<Row<'a>>) -> T,
        add: Option<Row<'_>>,
    ) -> Result<T, String> {
        let failed = |e: std::io::Error| format!("cannot write {}: {e}", self.file().display());
        self.directories(true)?;
        let create = |name: &str| {
            let mut options = OpenOptions::new();
            options
                .write(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW);
            options.open(self.dir.join(name))
        };
        let lock = create("keys.lock").map_err(failed)?;
        lock.lock().map_err(failed)?;
        let text = self.read()?;
        let mut rows = self.rows(&text)?;
        let result = edit(&mut rows);
        if add
            .as_ref()
            .is_some_and(|new| rows.iter().any(|r| r.name == new.name))
        {
            return Err("the candidate generation already exists".into());
        }
        let mut out = Zeroizing::new(String::from(TITLE));
        for r in rows.iter().chain(&add) {
            for part in [r.name, "\t", r.to, "\t", r.key, "\n"] {
                out.push_str(part);
            }
        }
        // 上次中断留下的半份直接去掉，免得沿用它的权限。
        let next = self.dir.join("keys.new");
        match fs::remove_file(&next) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(failed(e)),
            _ => {}
        }
        let write = |mut file: File| {
            file.write_all(out.as_bytes())?;
            file.sync_all()?;
            fs::rename(&next, self.file())
        };
        create("keys.new").and_then(write).map_err(failed)?;
        Ok(result)
    }
    pub(super) fn set(&self, name: &str, to: &str, key: &str) -> Result<bool, String> {
        self.change(|rows| take(rows, name), Some(Row { name, to, key }))
    }
    pub(super) fn create(&self, name: &str, to: &str, key: &str) -> Result<(), String> {
        self.change(|_| (), Some(Row { name, to, key }))
    }
    pub(super) fn get(&self, name: &str) -> Result<Option<(Secret, String)>, String> {
        let text = self.read()?;
        let rows = self.rows(&text)?;
        let found = rows.iter().find(|r| r.name == name);
        Ok(found.map(|r| (Secret::new(r.key.into()), r.to.into())))
    }
    pub(super) fn list(&self) -> Result<Vec<Entry>, String> {
        let text = self.read()?;
        let entry = |r: &Row| Entry {
            name: r.name.into(),
            to: r.to.into(),
        };
        Ok(self.rows(&text)?.iter().map(entry).collect())
    }
    pub(super) fn remove(&self, name: &str) -> Result<bool, String> {
        if self.get(name)?.is_none() {
            return Ok(false);
        }
        self.change(|rows| take(rows, name), None)
    }
}

fn take(rows: &mut Vec<Row>, name: &str) -> bool {
    let before = rows.len();
    rows.retain(|r| r.name != name);
    rows.len() < before
}

/// 主人是当前用户，而且没有给别人 `others` 里的权限。
fn private(
    path: &Path,
    meta: &std::io::Result<fs::Metadata>,
    others: u32,
    want: &str,
) -> Result<(), String> {
    let path = path.display();
    let meta = meta
        .as_ref()
        .map_err(|e| format!("cannot look up {path}: {e}"))?;
    // SAFETY: 没有参数，也不会失败。
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err(format!(
            "{path} does not belong to the current user, so keys cannot be kept there"
        ));
    }
    if meta.mode() & others != 0 {
        return Err(format!(
            "other users can access {path}, so keys cannot be kept there; run `chmod {want} {path}`"
        ));
    }
    Ok(())
}
