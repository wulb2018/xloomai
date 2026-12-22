//! 记下线换成了哪个镜像，宿主重启以后接着用。只记线自己或者主控线换上的，不记宿主命令换的。
use super::*;
use std::io::Write;

const TITLE: &str =
    "# X 宿主记录的当前版本，每行是线名、启动镜像的摘要、现在镜像的摘要和位置，不要手改";

struct Entry {
    /// 启动参数给的镜像。它变了说明人换了新的起点，这条记录就不再用。
    start: String,
    digest: String,
    path: PathBuf,
}

/// 核对过位置、可以试着织入的镜像。
struct Saved {
    path: PathBuf,
    digest: String,
}

pub(super) struct Versions {
    file: PathBuf,
    entries: BTreeMap<String, Entry>,
}

impl Versions {
    fn load(file: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("读取版本记录 {} 失败：{e}", file.display())),
        };
        let mut entries = BTreeMap::new();
        for (i, line) in text.lines().enumerate() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.splitn(4, '\t').map(str::to_owned);
            let mut next = || {
                parts
                    .next()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("版本记录 {} 第 {} 行无效", file.display(), i + 1))
            };
            let name = next()?;
            let entry = Entry {
                start: next()?,
                digest: next()?,
                path: next()?.into(),
            };
            entries.insert(name, entry);
        }
        Ok(Self {
            file: file.into(),
            entries,
        })
    }

    /// 记录自己，和写新的时候放在旁边的。
    pub(super) fn files(&self) -> [PathBuf; 2] {
        let mut next = self.file.clone().into_os_string();
        next.push(".new");
        [self.file.clone(), next.into()]
    }

    /// 先写到旁边再改名，中途断电也不会留下半份。
    fn save(&self) -> Result<(), String> {
        let mut text = format!("{TITLE}\n");
        for (name, e) in &self.entries {
            let path = e.path.to_str().ok_or("镜像路径不是 Unicode")?;
            if path.contains(['\n', '\r']) {
                return Err("镜像路径里有换行".into());
            }
            text += &format!("{name}\t{}\t{}\t{path}\n", e.start, e.digest);
        }
        let [file, next] = self.files();
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&next)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&next, &file)
        };
        write().map_err(|e| format!("写入 {} 失败：{e}", self.file.display()))
    }
}

impl Inner {
    /// 这些线刚换上新镜像。写不进去不影响换线，只是重启以后会回到旧版本，所以记一条日志。
    pub(super) fn remember(&mut self, members: &[StrandId]) {
        let Some(versions) = &mut self.versions else {
            return;
        };
        for f in members.iter().filter_map(|id| self.strands.get(id)) {
            let Some((start, m)) = f.lineage.start.as_ref().zip(f.plan.native.as_ref()) else {
                continue;
            };
            if *start == m.info.digest {
                versions.entries.remove(&f.name);
                continue;
            }
            let entry = Entry {
                start: start.clone(),
                digest: m.info.digest.clone(),
                path: m.info.path.clone(),
            };
            versions.entries.insert(f.name.clone(), entry);
        }
        if let Err(e) = versions.save() {
            self.events.push(Event::Log {
                id: 0,
                name: "x_runtime".into(),
                msg: format!("没能记下现在的版本，重启以后会用旧版本。{e}"),
            });
        }
    }

    /// 上次换上的镜像在哪里。只接受仍在放行目录里的。
    fn remembered(&self, base: &Prepared) -> Option<(PathBuf, Result<Saved, String>)> {
        let entry = self.versions.as_ref()?.entries.get(&base.header.name)?;
        Some((entry.path.clone(), self.usable(entry, base)))
    }

    fn usable(&self, entry: &Entry, base: &Prepared) -> Result<Saved, String> {
        if entry.start != base.plan.digest() {
            return Err("启动用的镜像已经换过，以它为准".into());
        }
        let allowed =
            |p: &Path| self.reweave_from.iter().any(|r| p.starts_with(r)) || self.manage.permits(p);
        match entry.path.canonicalize() {
            Err(_) => Err("找不到镜像".into()),
            Ok(p) if !allowed(&p) => Err("镜像不在放行的目录里".into()),
            Ok(path) => Ok(Saved {
                path,
                digest: entry.digest.clone(),
            }),
        }
    }
}

impl Runtime {
    /// 把线换成了哪个镜像记在 `file` 里，下次启动时 [`Runtime::weave`] 接着用。文件可以还不存在。
    /// 能改这个文件的人就能决定运行哪个镜像，它要和宿主程序一样管好。
    pub fn remember_versions(&mut self, file: &Path) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline：测试运行时不能记录版本".into());
        }
        let versions = Versions::load(file)?;
        let mut st = self.st();
        if !st.strands.is_empty() {
            return Err("版本记录须在织入前设置".into());
        }
        st.versions = Some(versions);
        Ok(())
    }

    /// 有记录时改用上次换上的镜像。用不了就说明原因，回到启动参数给的镜像。
    pub(super) fn weave_latest(&self, base: Prepared) -> Result<StrandId, String> {
        let saved = self.st().remembered(&base);
        let Some((image, saved)) = saved else {
            return self.weave_first(base);
        };
        let name = base.header.name.clone();
        let mut failed = None;
        let resumed = saved.and_then(|saved| {
            let mut new = swap::read(&self.images, &saved.path).map_err(|e| e.describe())?;
            if new.plan.digest() != saved.digest || new.header.name != name {
                return Err("镜像在换上以后被改过".into());
            }
            new.lineage.start = base.lineage.start.clone();
            let id = self.weave_first(new)?;
            if self.state(id) != Some(State::Failed) {
                return Ok(id);
            }
            failed = Some(id);
            let why = self.st().why_inactive(id);
            self.unweave(id);
            Err(why)
        });
        let (id, error) = match resumed {
            Ok(id) => (id, None),
            Err(e) => (self.weave_first(base)?, Some(e)),
        };
        self.st().events.push(Event::Resumed {
            id,
            name,
            image: image.display().to_string(),
            failed,
            error,
        });
        Ok(id)
    }
}
