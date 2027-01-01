//! 记下线换成了哪个镜像、线插入了哪些线，宿主重启以后接着用。只记线自己或者主控线做的，不记宿主命令做的。
use super::*;
use std::io::Write;

const TITLE: &str =
    "# Current versions, recorded by the X host: strand name, digest of the image used at startup, digest and path of the current image. Do not edit
# Lines that start with + are strands inserted by other strands: batch number, inserting strand, strand name, digest and path of the image, in the order of insertion";

/// 由别的线插入的线。
#[derive(Clone)]
pub(super) struct Planted {
    /// 同一次请求插入的，这个数相同。
    pub(super) block: u64,
    pub(super) owner: String,
    pub(super) name: String,
    pub(super) digest: String,
    pub(super) path: PathBuf,
}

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
    plugins: Vec<Planted>,
}

impl Versions {
    fn load(file: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                return Err(format!(
                    "cannot read version record {}: {e}",
                    file.display()
                ))
            }
        };
        let mut entries = BTreeMap::new();
        let mut plugins = vec![];
        for (i, line) in text.lines().enumerate() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = || {
                format!(
                    "version record {}, line {} is invalid",
                    file.display(),
                    i + 1
                )
            };
            let planted = line.strip_prefix("+\t");
            let count = if planted.is_some() { 5 } else { 4 };
            let mut parts = planted
                .unwrap_or(line)
                .splitn(count, '\t')
                .map(str::to_owned);
            let mut next = || parts.next().filter(|s| !s.is_empty()).ok_or_else(bad);
            if planted.is_some() {
                plugins.push(Planted {
                    block: next()?.parse().map_err(|_| bad())?,
                    owner: next()?,
                    name: next()?,
                    digest: next()?,
                    path: next()?.into(),
                });
                continue;
            }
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
            plugins,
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
        fn plain(path: &Path) -> Result<&str, String> {
            let path = path.to_str().ok_or("the image path is not Unicode")?;
            if path.contains(['\n', '\r']) {
                return Err("the image path has a line break".into());
            }
            Ok(path)
        }
        let mut text = format!("{TITLE}\n");
        for (name, e) in &self.entries {
            text += &format!("{name}\t{}\t{}\t{}\n", e.start, e.digest, plain(&e.path)?);
        }
        for p in &self.plugins {
            let path = plain(&p.path)?;
            text += &format!(
                "+\t{}\t{}\t{}\t{}\t{path}\n",
                p.block, p.owner, p.name, p.digest
            );
        }
        let [file, next] = self.files();
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&next)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&next, &file)
        };
        write().map_err(|e| format!("cannot write {}: {e}", self.file.display()))
    }
}

impl Inner {
    /// 这些线刚换上新镜像。写不进去不影响换线，只是重启以后会回到旧版本，所以记一条日志。
    pub(super) fn remember(&mut self, members: &[StrandId]) {
        let Some(versions) = &mut self.versions else {
            return;
        };
        for (id, f) in members
            .iter()
            .filter_map(|id| self.strands.get_key_value(id))
        {
            let Some(m) = &f.plan.native else { continue };
            if self.manage.plugins.holds(f.lineage.root(*id)) {
                let mut plugins = versions.plugins.iter_mut();
                if let Some(p) = plugins.find(|p| p.name == f.name) {
                    p.digest = m.info.digest.clone();
                    p.path = m.info.path.clone();
                }
                continue;
            }
            let Some(start) = &f.lineage.start else {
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
                msg: format!("cannot record the current version; the old version will be used after a restart. {e}"),
            });
        }
    }

    /// 一次请求做成了，新插入的线从此归发起请求的线，`members` 是换上的和插入的。
    /// 拆出的不用管，线不在了记录自己会清掉。
    pub(super) fn planted(&mut self, order: &manage::Order, members: &[StrandId]) {
        let Some(plug) = order.plug() else { return };
        let upgrade = order.upgrade();
        let fresh = &members[upgrade.members.len()..];
        for (id, line) in fresh.iter().zip(&upgrade.inserted) {
            let name = line.name.clone();
            self.manage.plugins.add(plug.owner, *id, name);
        }
        let Some(versions) = &mut self.versions else {
            return;
        };
        let gone = upgrade.removed.iter().map(|r| &r.name);
        // 以前没有装回来的同名的线，也由新的代替。
        let gone: Vec<_> = gone
            .chain(upgrade.inserted.iter().map(|i| &i.name))
            .collect();
        versions.plugins.retain(|p| !gone.contains(&&p.name));
        let block = versions.plugins.iter().map(|p| p.block).max();
        let block = block.unwrap_or_default() + 1;
        for f in fresh.iter().filter_map(|id| self.strands.get(id)) {
            let Some(m) = &f.plan.native else { continue };
            versions.plugins.push(Planted {
                block,
                owner: upgrade.name.clone(),
                name: f.name.clone(),
                digest: m.info.digest.clone(),
                path: m.info.path.clone(),
            });
        }
    }

    /// 上次插入、要装回来的线。
    pub(super) fn saved_plugins(&self) -> Vec<Planted> {
        let versions = self.versions.as_ref();
        versions.map(|v| v.plugins.clone()).unwrap_or_default()
    }

    pub(super) fn reinserted(&mut self, p: &Planted, id: Option<StrandId>, error: Option<String>) {
        self.events.push(Event::Reinserted {
            id,
            owner: p.owner.clone(),
            name: p.name.clone(),
            image: p.path.display().to_string(),
            error,
        });
    }

    /// 上次换上的镜像在哪里。只接受仍在放行目录里的。
    fn remembered(&self, base: &Prepared) -> Option<(PathBuf, Result<Saved, String>)> {
        let entry = self.versions.as_ref()?.entries.get(&base.header.name)?;
        Some((entry.path.clone(), self.usable(entry, base)))
    }

    fn usable(&self, entry: &Entry, base: &Prepared) -> Result<Saved, String> {
        if entry.start != base.plan.digest() {
            return Err("the image used at startup was replaced, so that one is used".into());
        }
        Ok(Saved {
            path: self.usable_image(&entry.path, None)?,
            digest: entry.digest.clone(),
        })
    }

    /// 记录里的镜像还能不能用。`owner` 是插入它的线。
    pub(super) fn usable_image(&self, path: &Path, owner: Option<&str>) -> Result<PathBuf, String> {
        let path = path.canonicalize().map_err(|_| "cannot find the image")?;
        let mut roots = self.reweave_from.iter();
        let allowed = roots.any(|r| path.starts_with(r))
            || self.manage.permits(&path)
            || owner.is_some_and(|o| self.manage.plugins.permits(o, &path));
        match allowed {
            true => Ok(path),
            false => Err("the image is not in a granted directory".into()),
        }
    }
}

impl Runtime {
    /// 把线换成了哪个镜像记在 `file` 里，下次启动时 [`Runtime::weave`] 接着用。文件可以还不存在。
    /// 能改这个文件的人就能决定运行哪个镜像，它要和宿主程序一样管好。
    pub fn remember_versions(&mut self, file: &Path) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: the test runtime cannot record versions".into());
        }
        let versions = Versions::load(file)?;
        let mut st = self.st();
        if !st.strands.is_empty() {
            return Err("version records must be set before weaving".into());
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
                return Err("the image was changed after it replaced the old one".into());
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
