//! 项目里的源码（project.md 第 3 节）。
use super::*;
use crate::sha256;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    sync::atomic::{AtomicU64, Ordering},
};

const MAX_FILE: u64 = 1 << 20;
const MAX_FILES: usize = 10_000;
/// `x` 放缓存的目录，不列出，也不进版本库。写文件时的半成品也放在这里。
const CACHE: &str = ".x";

fn failed(what: &str, e: io::Error) -> Failure {
    Failure::Failed(format!("cannot {what}: {e}"))
}

/// 路径里的一段。除了规范写明的，还排除 Windows 上不能用或含义不同的名字，免得项目换个系统就打不开。
fn segment(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(stem.strip_prefix("COM").or(stem.strip_prefix("LPT")), Some(n) if n.len() == 1 && n != "0" && n.as_bytes()[0].is_ascii_digit());
    let strange = |c: char| c.is_control() || r#"\:<>"|?*"#.contains(c);
    !s.is_empty()
        && !s.starts_with('.')
        && !s.ends_with(['.', ' '])
        && !device
        && !s.contains(strange)
}

fn source(name: &str) -> bool {
    name == "x.pack"
        || name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| matches!(ext, "x" | "md" | "txt" | "json"))
}

/// 换行符是不是 `\r\n`，看第一个换行。
fn crlf(bytes: &[u8]) -> bool {
    let end = bytes.iter().position(|b| *b == b'\n');
    end.is_some_and(|i| i > 0 && bytes[i - 1] == b'\r')
}

fn read(path: &Path, name: &str) -> Result<Vec<u8>, Failure> {
    let mut data = vec![];
    let file = File::open(path).and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut data));
    match file {
        Err(e) if e.kind() == ErrorKind::NotFound => Err(Failure::Missing(name.into())),
        Err(e) => Err(failed(&format!("read {name}"), e)),
        Ok(n) if n as u64 > MAX_FILE => Err(Failure::TooLarge(name.into())),
        Ok(_) => Ok(data),
    }
}

/// 改动以前的样子和改动以后的内容。
struct Step<'a> {
    name: &'a str,
    path: PathBuf,
    old: Option<Vec<u8>>,
    new: Option<Vec<u8>>,
}

impl Opened {
    /// 项目里由宿主和 `x` 管的目录：`build` 和放镜像的目录。
    fn reserved(&self, path: &Path) -> bool {
        path.starts_with(self.root.join("build")) || path.starts_with(&self.images)
    }

    /// 找到一个文件。返回它的位置，和现在有没有。大小写和磁盘上不一致时不算找到。
    fn locate(&self, name: &str) -> Result<(PathBuf, bool), Failure> {
        let bad = || Failure::BadPath(name.into());
        let parts: Vec<_> = name.split('/').collect();
        if !parts.iter().all(|s| segment(s)) || !source(parts[parts.len() - 1]) {
            return Err(bad());
        }
        let path = self.root.join(parts.iter().collect::<PathBuf>());
        if self.reserved(&path) {
            return Err(bad());
        }
        let mut at = self.root.clone();
        for (i, part) in parts.iter().enumerate() {
            let next = at.join(part);
            let meta = match fs::symlink_metadata(&next) {
                Ok(meta) => meta,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    return if at.canonicalize().is_ok_and(|real| real == at) {
                        Ok((path, false))
                    } else {
                        Err(bad())
                    }
                }
                Err(e) => return Err(failed(&format!("look up {name}"), e)),
            };
            let wanted = if i + 1 == parts.len() {
                meta.is_file()
            } else {
                meta.is_dir()
            };
            // 链接可能通向项目外面，一律不走。
            if meta.file_type().is_symlink() || !wanted {
                return Err(bad());
            }
            at = next;
        }
        match at.canonicalize() {
            Ok(real) if real == at => Ok((path, true)),
            Ok(_) => Err(bad()),
            Err(e) => Err(failed(&format!("look up {name}"), e)),
        }
    }

    pub(super) fn list(&self) -> Result<Vec<Entry>, Failure> {
        let mut found = vec![];
        let mut dirs = vec![(self.root.clone(), String::new())];
        while let Some((dir, prefix)) = dirs.pop() {
            let what = format!(
                "list {}",
                if prefix.is_empty() {
                    "the project"
                } else {
                    &prefix
                }
            );
            for entry in fs::read_dir(&dir).map_err(|e| failed(&what, e))? {
                let entry = entry.map_err(|e| failed(&what, e))?;
                let name = entry.file_name();
                let Some(name) = name.to_str().filter(|n| segment(n)) else {
                    continue;
                };
                let (kind, path) = (entry.file_type(), entry.path());
                let kind = kind.map_err(|e| failed(&what, e))?;
                if self.reserved(&path) {
                    continue;
                }
                let full = format!("{prefix}{name}");
                if kind.is_dir() {
                    dirs.push((path, format!("{full}/")));
                } else if kind.is_file() && source(name) {
                    if found.len() == MAX_FILES {
                        return Err(Failure::Failed(format!("more than {MAX_FILES} files")));
                    }
                    // 太大的读不了也改不了，所以没有版本。
                    let (size, rev) = match read(&path, &full) {
                        Ok(data) => (data.len() as u64, sha256::hex(&data)),
                        Err(Failure::TooLarge(_)) => {
                            let meta = entry.metadata().map_err(|e| failed(&what, e))?;
                            (meta.len(), String::new())
                        }
                        // 列出以后被别人删了。
                        Err(Failure::Missing(_)) => continue,
                        Err(e) => return Err(e),
                    };
                    found.push(Entry {
                        path: full,
                        size,
                        rev,
                    });
                }
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(found)
    }

    pub(super) fn read(&self, name: &str) -> Result<Answer, Failure> {
        let (path, true) = self.locate(name)? else {
            return Err(Failure::Missing(name.into()));
        };
        let data = read(&path, name)?;
        let rev = sha256::hex(&data);
        let text = String::from_utf8(data).map_err(|_| Failure::NotText(name.into()))?;
        let text = text.replace("\r\n", "\n");
        Ok(Answer::Read { text, rev })
    }

    /// 先全部核对，再写好半成品，最后逐个改名。中途出错就把改过的恢复。
    pub(super) fn write(&self, changes: &[Change]) -> Result<(), Failure> {
        let mut seen = HashSet::new();
        let mut steps = vec![];
        for change in changes {
            steps.push(self.prepare(change)?);
            // Windows 上只差大小写的是同一个文件，别的系统上也不要造出这样的两个文件。
            if !seen.insert(change.path.to_lowercase()) {
                return Err(Failure::BadPath(change.path.clone()));
            }
        }
        if steps.is_empty() {
            return Ok(());
        }
        let stage = Stage::new(&self.root).map_err(|e| failed("prepare to write", e))?;
        for (i, step) in steps.iter().enumerate() {
            let save = |kind: &str, data: &Option<Vec<u8>>| match data {
                Some(data) => stage.save(kind, i, data, &step.path),
                None => Ok(()),
            };
            save("new", &step.new)
                .and_then(|_| save("old", &step.old))
                .map_err(|e| failed(&format!("write {}", step.name), e))?;
        }
        let mut dirs = vec![];
        for (i, step) in steps.iter().enumerate() {
            let Err(e) = self.commit(&stage, i, step, &mut dirs) else {
                continue;
            };
            let mut lost = vec![];
            for (i, step) in steps[..i].iter().enumerate().rev() {
                let undone = match step.old {
                    Some(_) => replace(&stage.file("old", i), &step.path),
                    None => fs::remove_file(&step.path),
                };
                if undone.is_err() {
                    lost.push(step.name);
                }
            }
            // 只删自己新建的，里面有了别的文件就留着。
            for dir in dirs.iter().rev() {
                let _ = fs::remove_dir(dir);
            }
            if lost.is_empty() {
                return Err(e);
            }
            stage.keep();
            let why = match e {
                Failure::Failed(why) => why,
                _ => "a file changed again while it was being written".into(),
            };
            return Err(Failure::Failed(format!(
                "{why}, and {} could not be restored; the old content is in the {CACHE} directory of the project",
                lost.join(", ")
            )));
        }
        Ok(())
    }

    fn prepare<'a>(&self, change: &'a Change) -> Result<Step<'a>, Failure> {
        let name = change.path.as_str();
        let (path, exists) = self.locate(name)?;
        let stale = || Failure::Stale(name.into());
        let old = match (&change.base, exists) {
            (None, true) | (Some(_), false) => return Err(stale()),
            (None, false) if change.text.is_none() => return Err(Failure::Missing(name.into())),
            (None, false) => None,
            (Some(base), true) => {
                let data = read(&path, name)?;
                if sha256::hex(&data) != *base {
                    return Err(stale());
                }
                Some(data)
            }
        };
        let new = change.text.as_ref().map(|text| {
            let text = text.replace("\r\n", "\n");
            if old.as_deref().is_some_and(crlf) {
                text.replace('\n', "\r\n").into_bytes()
            } else {
                text.into_bytes()
            }
        });
        if new.as_ref().is_some_and(|d| d.len() as u64 > MAX_FILE) {
            return Err(Failure::TooLarge(name.into()));
        }
        Ok(Step {
            name,
            path,
            old,
            new,
        })
    }

    fn commit(
        &self,
        stage: &Stage,
        i: usize,
        step: &Step,
        dirs: &mut Vec<PathBuf>,
    ) -> Result<(), Failure> {
        // 核对以后可能又被人改了，动手以前再看一遍。
        let now = match self.locate(step.name)? {
            (path, true) => Some(read(&path, step.name)?),
            (_, false) => None,
        };
        if now != step.old {
            return Err(Failure::Stale(step.name.into()));
        }
        let done = if step.new.is_some() {
            make_parents(&step.path, dirs).and_then(|_| replace(&stage.file("new", i), &step.path))
        } else {
            retry(|| fs::remove_file(&step.path))
        };
        done.map_err(|e| failed(&format!("write {}", step.name), e))
    }
}

fn make_parents(path: &Path, made: &mut Vec<PathBuf>) -> io::Result<()> {
    let parent = path.parent().unwrap();
    if parent.is_dir() {
        return Ok(());
    }
    make_parents(parent, made)?;
    fs::create_dir(parent)?;
    made.push(parent.into());
    Ok(())
}

pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    retry(|| fs::rename(from, to))
}

/// Windows 上杀毒软件和索引服务会短暂占用刚改过的文件。
fn retry(mut act: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    #[cfg(windows)]
    for _ in 0..20 {
        match act() {
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                std::thread::sleep(Duration::from_millis(20));
            }
            done => return done,
        }
    }
    act()
}

/// 半成品放在项目自己的缓存目录里，和源码在同一个磁盘上，改名才是一步完成的。
struct Stage(PathBuf, std::cell::Cell<bool>);

impl Stage {
    fn new(root: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let cache = root.join(CACHE);
        match fs::create_dir(&cache) {
            Ok(()) => fs::write(cache.join(".gitignore"), "*\n")?,
            Err(e) => match fs::symlink_metadata(&cache) {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Err(io::Error::other(format!("{CACHE} is not a directory"))),
                Err(_) => return Err(e),
            },
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = cache.join(format!("write-{}-{id}", std::process::id()));
        fs::create_dir(&dir)?;
        Ok(Self(dir, std::cell::Cell::new(true)))
    }
    fn file(&self, kind: &str, i: usize) -> PathBuf {
        self.0.join(format!("{i}.{kind}"))
    }
    /// 写到磁盘上才算数。目标已经有的话，沿用它的权限。
    fn save(&self, kind: &str, i: usize, data: &[u8], target: &Path) -> io::Result<()> {
        let path = self.file(kind, i);
        let mut file = File::create(&path)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        match fs::metadata(target) {
            Ok(meta) => fs::set_permissions(&path, meta.permissions()),
            Err(_) => Ok(()),
        }
    }
    /// 没能恢复时留着，好让人找回来。
    fn keep(&self) {
        self.1.set(false);
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if self.1.get() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
