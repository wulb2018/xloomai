//! 线自己插入、拆出别的线（types.md 8.8）：放行、归属、能不能装拆，以及下次启动时装回来。
//! 排队和执行同替换别的线，见 `manage.rs`。
use super::*;
use swap::Refusal;
use versions::Planted;

/// 宿主放行的一项：哪根线，能从哪个目录插入。
struct Grant {
    strand: String,
    root: PathBuf,
}

/// 由别的线插入的一根线。两个编号都是第一次织入时的，换多少次版本都不变。
struct Plugin {
    root: StrandId,
    owner: StrandId,
    name: String,
}

type Turns = Arc<Mutex<HashMap<StrandId, u64>>>;

#[derive(Default)]
pub(super) struct Plugins {
    grants: Vec<Grant>,
    /// 按插入的先后。
    list: Vec<Plugin>,
    /// 还有请求没做完的线，和请求的序号。
    turns: Turns,
    count: u64,
}

impl Plugins {
    fn roots(&self, strand: &str) -> Vec<PathBuf> {
        let mine = self.grants.iter().filter(|g| g.strand == strand);
        mine.map(|g| g.root.clone()).collect()
    }
    pub(super) fn permits(&self, strand: &str, image: &Path) -> bool {
        let mut mine = self.grants.iter().filter(|g| g.strand == strand);
        mine.any(|g| image.starts_with(&g.root))
    }
    pub(super) fn expected(&self) -> bool {
        !self.grants.is_empty()
    }
    pub(super) fn holds(&self, root: StrandId) -> bool {
        self.list.iter().any(|p| p.root == root)
    }
    pub(super) fn add(&mut self, owner: StrandId, root: StrandId, name: String) {
        self.list.push(Plugin { root, owner, name });
    }
    /// 一根线同时只能有一个没做完的请求。
    fn turn(&mut self, owner: StrandId) -> Result<Arc<Turn>, Refusal> {
        self.count += 1;
        let serial = self.count;
        let mut turns = self.turns.lock().unwrap();
        if turns.contains_key(&owner) {
            return Err(Refusal::Busy);
        }
        turns.insert(owner, serial);
        Ok(Arc::new(Turn {
            turns: self.turns.clone(),
            owner,
            serial,
        }))
    }
}

/// 占着“请求还没做完”的位置，做完或者作废时让出。
pub(super) struct Turn {
    turns: Turns,
    owner: StrandId,
    serial: u64,
}
impl Turn {
    pub(super) fn release(&self) {
        let mut turns = self.turns.lock().unwrap();
        if turns.get(&self.owner) == Some(&self.serial) {
            turns.remove(&self.owner);
        }
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        self.release()
    }
}

/// 一次装拆请求里，镜像以外的内容。
pub(super) struct Plug {
    pub(super) owner: StrandId,
    by: StrandId,
    retire: Vec<String>,
    /// 这次调用从哪些线里一路过来。
    callers: Vec<StrandId>,
    pub(super) turn: Arc<Turn>,
}

/// 一次装拆要动哪些线。镜像用它们在请求里的下标表示。
#[derive(PartialEq)]
pub(super) struct Scene {
    /// 同一个块里拆出又插入，换成新版本。
    pub(super) replaced: Vec<(StrandId, usize)>,
    pub(super) inserted: Vec<usize>,
    /// 连同它们自己装的。
    pub(super) retired: Vec<StrandId>,
}

/// 不改动任何线的检查，读好镜像，顺序和请求里写的一样。
pub(super) fn examine(
    inner: &Arc<Mutex<Inner>>,
    by: StrandId,
    callers: Vec<StrandId>,
    changes: Vec<(String, String)>,
) -> Result<(Plug, Scene, Vec<Prepared>), Refusal> {
    let (mut insert, mut retire) = (vec![], vec![]);
    for (kind, text) in changes {
        match kind.as_str() {
            "insert" => insert.push(text),
            _ => retire.push(text),
        }
    }
    // 先看放行，没有放行时不透露别的情况。
    let (store, files, turn, owner) = {
        let mut st = Locked::new(inner);
        let boss = st.strands.get(&by).ok_or(Refusal::Denied)?;
        let (name, owner) = (boss.name.clone(), boss.lineage.root(by));
        let roots = st.manage.plugins.roots(&name);
        // 放行撤回以后，以前插入的还可以拆。
        if roots.is_empty() && !st.manage.plugins.list.iter().any(|p| p.owner == owner) {
            return Err(Refusal::Denied);
        }
        let locate = |path: &String| swap::locate(&roots, path);
        let files = insert.iter().map(locate).collect::<Result<Vec<_>, _>>()?;
        let turn = st.manage.plugins.turn(owner)?;
        (st.images.clone(), files, turn, owner)
    };
    let mut images = Vec::with_capacity(files.len());
    for file in &files {
        images.push(swap::read(&store, file)?);
    }
    let plug = Plug {
        owner,
        by,
        retire,
        callers,
        turn,
    };
    let st = Locked::new(inner);
    let nodes: Vec<_> = images.iter().collect();
    let scene = st.arrange(&plug, &nodes)?;
    drop(st);
    Ok((plug, scene, images))
}

fn conflict<T>(msg: String) -> Result<T, Refusal> {
    Err(Refusal::Conflict(msg))
}

impl Inner {
    /// 第一次织入时编号是 `root` 的线，现在的编号。正在换的时候没有。
    fn at(&self, root: StrandId) -> Option<StrandId> {
        let mut all = self.strands.iter();
        let hit = all.find(|(id, f)| f.lineage.root(**id) == root);
        hit.map(|(id, _)| *id)
    }

    /// 线还在，包括正在换、暂时不在表里的。
    fn present(&self, root: StrandId) -> bool {
        self.at(root).is_some()
            || self.replacing.iter().any(|m| m.ids.contains(&root))
            || self.txns.iter().any(|t| {
                let mut old = t.fallbacks.iter();
                old.any(|(id, p)| p.lineage.root(*id) == root)
            })
    }

    /// 这根线插入过、现在还在的线，先插入的在前。
    pub(super) fn inserted(&self, by: StrandId) -> Vec<String> {
        let Some(boss) = self.strands.get(&by) else {
            return vec![];
        };
        let owner = boss.lineage.root(by);
        let list = self.manage.plugins.list.iter();
        list.filter(|p| p.owner == owner && self.present(p.root))
            .map(|p| p.name.clone())
            .collect()
    }

    /// `roots` 和它们装的、它们装的又装的线。
    pub(super) fn brood(&self, mut roots: Vec<StrandId>) -> Vec<StrandId> {
        let mut i = 0;
        while let Some(owner) = roots.get(i).copied() {
            let list = self.manage.plugins.list.iter();
            roots.extend(list.filter(|p| p.owner == owner).map(|p| p.root));
            i += 1;
        }
        roots
    }

    /// 拆出这根线时一起拆出的：它自己，它装的、它们又装的。
    pub(super) fn taken_with(&self, id: StrandId) -> Vec<StrandId> {
        let Some(f) = self.strands.get(&id) else {
            return vec![];
        };
        let brood = self.brood(vec![f.lineage.root(id)]);
        brood.into_iter().filter_map(|root| self.at(root)).collect()
    }

    pub(super) fn retire_all(&mut self, id: StrandId) {
        for id in self.taken_with(id) {
            self.retire(id)
        }
    }

    /// 插入它的线已经不在了的，跟着拆出。返回有没有要拆的。
    pub(super) fn reap(&mut self) -> bool {
        if self.manage.plugins.list.is_empty() {
            return false;
        }
        let mut list = std::mem::take(&mut self.manage.plugins.list);
        list.retain(|p| self.present(p.root));
        let orphans = list.iter().filter(|p| !self.present(p.owner));
        let orphans = orphans.filter_map(|p| self.at(p.root));
        let orphans: Vec<_> = orphans.filter(|id| !self.strands[id].retired).collect();
        self.manage.plugins.list = list;
        orphans.iter().for_each(|id| self.retire(*id));
        !orphans.is_empty()
    }

    /// 插入 `order` 里那些线的线还在不在。不在了就不该再装上。
    pub(super) fn orphaned(&self, origin: &manage::Origin) -> bool {
        match origin {
            manage::Origin::Managed(order) => {
                order.plug().is_some_and(|plug| !self.present(plug.owner))
            }
            _ => false,
        }
    }

    /// 还没有结果的事务里的线，可能换成新的、可能退回。
    fn unsettled(&self, id: StrandId) -> bool {
        self.txns.iter().any(|t| t.members.contains(&id)) || self.manage.awaited(id)
    }

    /// 叫这个名字的线正在换或者正在拆出，暂时不在表里。
    fn moving(&self, name: &str) -> bool {
        self.replacing.iter().any(|m| m.name == name)
            || self.txns.iter().any(|t| {
                let mut old = t.fallbacks.values();
                old.any(|p| p.header.name == name)
            })
    }

    /// 按现在的样子看能不能装拆。没有通过时什么都没有动。
    pub(super) fn arrange(&self, plug: &Plug, images: &[&Prepared]) -> Result<Scene, Refusal> {
        let boss = self.strands.get(&plug.by).ok_or(Refusal::Denied)?;
        let names: Vec<&String> = images.iter().map(|p| &p.header.name).collect();
        for (i, p) in images.iter().enumerate() {
            if p.plan.native.is_none() {
                return Err(Refusal::Image(format!(
                    "{} is not an image built by X",
                    names[i]
                )));
            }
            if names[..i].contains(&names[i]) {
                return conflict(format!("two images both have strand {}", names[i]));
            }
        }
        let mut scene = Scene {
            replaced: vec![],
            inserted: vec![],
            retired: vec![],
        };
        let mut gone = vec![];
        for (i, name) in plug.retire.iter().enumerate() {
            if plug.retire[..i].contains(name) {
                return conflict(format!("`retire` is written twice for {name}"));
            }
            let mut mine = self.manage.plugins.list.iter();
            let hit =
                mine.find(|p| p.owner == plug.owner && p.name == *name && self.present(p.root));
            let Some(p) = hit else {
                return conflict(format!(
                    "{name} was not inserted by this strand, or it is already gone"
                ));
            };
            let id = self.still(p.root)?;
            match names.iter().position(|n| *n == name) {
                Some(new) => scene.replaced.push((id, new)),
                None => gone.push(p.root),
            }
        }
        scene.replaced.sort_by_key(|(_, new)| *new);
        for root in self.brood(gone) {
            scene.retired.push(self.still(root)?);
        }
        for (i, name) in names.iter().enumerate() {
            if scene.replaced.iter().any(|(_, new)| *new == i) {
                continue;
            }
            let same = self.strands.iter().find(|(_, f)| f.name == **name);
            if let Some((id, f)) = same {
                if f.retired || self.unsettled(*id) {
                    return Err(Refusal::Busy);
                }
                return conflict(format!("strand {name} is already running; to replace it, retire it in the same block first"));
            }
            if self.moving(name) {
                return Err(Refusal::Busy);
            }
            scene.inserted.push(i);
        }
        let replaced = scene.replaced.iter().map(|(id, _)| *id);
        let targets: Vec<_> = replaced.chain(scene.retired.iter().copied()).collect();
        self.removable(plug, &boss.name, &targets, &scene.retired)?;
        self.provided(images, &targets)?;
        for (old, new) in &scene.replaced {
            v5::keep::check(&self.strands[old], &images[*new].plan).map_err(Refusal::Conflict)?;
        }
        let nodes: Vec<_> = images.iter().map(|p| p.node()).collect();
        self.admit_final(&nodes, &targets.into_iter().collect())
            .map_err(Refusal::Conflict)?;
        Ok(scene)
    }

    /// 要拆、要换的线现在的编号。它自己正在换时过一会儿再来。
    fn still(&self, root: StrandId) -> Result<StrandId, Refusal> {
        let id = self.at(root).ok_or(Refusal::Busy)?;
        match self.strands[&id].retired || self.unsettled(id) {
            true => Err(Refusal::Busy),
            false => Ok(id),
        }
    }

    /// `targets` 会停下，其中的 `gone` 不再回来。
    fn removable(
        &self,
        plug: &Plug,
        boss: &str,
        targets: &[StrandId],
        gone: &[StrandId],
    ) -> Result<(), Refusal> {
        let name = |id: &StrandId| self.strands[id].name.as_str();
        if let Some(from) = targets.iter().find(|id| plug.callers.contains(id)) {
            return conflict(format!(
                "this call came from {}, and changing that strand would cancel the call",
                name(from)
            ));
        }
        if let Some(via) = self.leans_on(plug.by, targets) {
            return conflict(match via == boss {
                true => "a required dependency of this strand is provided by the strand to be removed, so this strand would stop too".into(),
                false => format!("this strand depends on the strand to be removed through {via}, so it would stop too"),
            });
        }
        let mut leaning = vec![];
        for (id, f) in &self.strands {
            if targets.contains(id) {
                continue;
            }
            let view = f.committed.iter().flat_map(|c| c.values());
            let on: Vec<_> = view.filter(|p| gone.contains(p)).map(name).collect();
            if !on.is_empty() {
                leaning.push(format!("{} requires {}", f.name, on.join(", ")));
            }
        }
        match leaning.is_empty() {
            true => Ok(()),
            false => conflict(format!("{}; remove them together", leaning.join("; "))),
        }
    }

    /// 新的线必需的依赖都有人提供。`leaving` 会停下，不算提供方。
    fn provided(&self, images: &[&Prepared], leaving: &[StrandId]) -> Result<(), Refusal> {
        let mut missing = vec![];
        for new in images {
            let needs = new.header.needs.iter();
            for n in needs.filter(|n| !n.optional && new.plan.membrane(&n.key).is_none()) {
                let given = |gives: &[Give]| gives.iter().any(|g| g.key == n.key);
                if images.iter().any(|p| given(&p.header.gives)) {
                    continue;
                }
                let what = format!("{} ({}@{})", n.key, n.iface.name, n.iface.major);
                let mut all = self.strands.iter();
                let hit = all.find(|(id, f)| !leaving.contains(id) && given(&f.gives));
                if let Some((id, f)) = hit {
                    if f.retired || self.unsettled(*id) {
                        return Err(Refusal::Busy);
                    }
                    if let Some(state) = f.idle(&n.key) {
                        missing.push(format!("{what}: its provider {} {state}", f.name));
                    }
                } else if self.swapping(&n.key) {
                    return Err(Refusal::Busy);
                } else if !self.hosted(&new.header.name, new.plan.waits(), n) {
                    missing.push(match v5::allowed::granted_noun(&n.iface) {
                        Some(noun) => {
                            format!(
                                "{what}: {noun} access has to be granted to {}",
                                new.header.name
                            )
                        }
                        None => format!("{what}: no strand provides it"),
                    });
                }
            }
            missing.extend(new.plan.membranes.iter().filter_map(|m| m.missing()));
        }
        match missing.is_empty() {
            true => Ok(()),
            false => conflict(format!("missing dependency {}", missing.join("; "))),
        }
    }
}

impl Strand {
    /// 现在不能提供 `key` 的原因。
    fn idle(&self, key: &str) -> Option<&'static str> {
        match self.state {
            _ if self.faulted.is_some() => Some("is broken"),
            State::Active if self.table.contains_key(key) => None,
            State::Active | State::Loading => Some("is starting"),
            State::Unloading => Some("is stopping"),
            State::Failed => Some("is broken"),
            State::Inactive => Some("is not active"),
        }
    }
}

impl Runtime {
    /// 放行：全名是 `strand` 的线可以插入 `dir` 里的镜像，也可以拆掉它自己插入的。默认不放行，可以多次调用，
    /// 运行中也可以。
    /// 织入镜像等于运行其中的任意机器码，目录的写权限要和宿主程序一样管好。
    pub fn allow_insert(&self, strand: &str, dir: &Path) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err(
                "offline: the test runtime cannot grant a directory for inserted strands".into(),
            );
        }
        if strand.is_empty() {
            return Err("a grant needs the full name of the strand".into());
        }
        let root = dir.canonicalize().ok().filter(|d| d.is_dir());
        let root =
            root.ok_or_else(|| format!("the image directory does not exist: {}", dir.display()))?;
        let mut st = self.st();
        let grants = &mut st.manage.plugins.grants;
        if !grants.iter().any(|g| g.strand == strand && g.root == root) {
            grants.push(Grant {
                strand: strand.into(),
                root,
            });
        }
        Ok(())
    }

    /// 收回 [`Runtime::allow_insert`]，没有放行过也算做成。`dir` 为空时收回这根线的全部。
    /// 已经插入的照常运行，那根线还可以拆掉它们。
    pub fn disallow_insert(&self, strand: &str, dir: Option<&Path>) {
        // 目录可能已经删掉了。
        let dir = dir.map(|d| d.canonicalize().unwrap_or_else(|_| d.into()));
        let keep = |g: &Grant| g.strand != strand || dir.as_ref().is_some_and(|d| *d != g.root);
        self.st().manage.plugins.grants.retain(keep);
    }

    /// 由别的线插入、现在还在的线：全名和编号，先插入的在前。
    /// 编号可能是以前的，用 [`Runtime::current`] 换成现在的。
    pub fn inserted(&self) -> Vec<(String, StrandId)> {
        let st = self.st();
        let list = st.manage.plugins.list.iter();
        list.filter(|p| st.present(p.root))
            .map(|p| (p.name.clone(), p.root))
            .collect()
    }

    /// 照版本记录，把上次运行时插入的线装回来。启动时要织入的线都织入以后调用一次。
    /// 装不回来的有一条 [`Event::Reinserted`] 说明原因，记录还在，下次再试。
    pub fn weave_inserted(&self) {
        let _orch = self.orch.lock();
        let saved = self.st().saved_plugins();
        for block in saved.chunk_by(|a, b| a.block == b.block) {
            let mut ready = vec![];
            for p in block {
                match self.replant(p) {
                    Ok(new) => ready.push((p, new)),
                    Err(e) => self.st().reinserted(p, None, Some(e)),
                }
            }
            let mut st = self.st();
            let nodes: Vec<_> = ready.iter().map(|(_, (_, new))| new.node()).collect();
            let admitted = st.admit_set(&nodes, &HashSet::new());
            drop(nodes);
            for (p, (owner, new)) in ready {
                let id = match &admitted {
                    Ok(()) => Some(Self::install(&mut st, new)),
                    Err(_) => None,
                };
                if let Some(id) = id {
                    st.manage.plugins.add(owner, id, p.name.clone());
                }
                st.reinserted(p, id, admitted.clone().err());
            }
            drop(st);
            self.settle();
        }
    }

    /// 核对记录里的一根线，返回插入它的线和读好的镜像。
    fn replant(&self, p: &Planted) -> Result<(StrandId, Prepared), String> {
        let owner =
            {
                let st = self.st();
                if st.strands.values().any(|f| f.name == p.name) {
                    return Err("there is already a strand with this name".into());
                }
                let mut same = st.strands.iter().filter(|(_, f)| f.name == p.owner);
                let owner = same.next().map(|(id, f)| f.lineage.root(*id));
                match (owner, same.next()) {
                    (Some(owner), None) => owner,
                    (None, _) => return Err(format!("{}, which inserted it, is missing", p.owner)),
                    _ => return Err(format!(
                        "more than one strand is named {}, so it is not clear which one owns it",
                        p.owner
                    )),
                }
            };
        let file = self.st().usable_image(&p.path, Some(&p.owner))?;
        let new = swap::read(&self.images, &file).map_err(|e| e.describe())?;
        if new.plan.digest() != p.digest || new.header.name != p.name {
            return Err("the image was changed after it was inserted".into());
        }
        Ok((owner, new))
    }
}
