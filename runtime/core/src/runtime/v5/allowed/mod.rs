//! 用户放行的文件夹和程序（spec/fs.md）。放行就是来了一个提供方，收回就是它走了，每次放行有自己的编号。
use super::*;
use crate::program::Program;
use bytes::{Input, Output};
use codec::{Codec, Slot};
use std::sync::OnceLock;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use x_files::Folder;
use x_xir::wire::Decl;
mod files;
mod programs;

/// 一次放行同时做几件事，别的排队。
const AT_ONCE: u32 = 8;

/// 用户放行给一个依赖的东西，见 [`Runtime::allow`]。
pub enum Allow {
    /// 一个文件夹，能不能写。
    Folder { dir: PathBuf, can_write: bool },
    /// 一个程序的完整路径。
    Program(PathBuf),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Folder,
    Program,
}

type Abi = (x_xir::Unit, Codec);

impl Kind {
    const ALL: [Self; 2] = [Self::Folder, Self::Program];

    fn iface(self) -> &'static str {
        match self {
            Self::Folder => "std.fs.Folder",
            Self::Program => "std.process.Program",
        }
    }
    fn of(iface: &IfaceInfo) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|k| iface.name == k.iface() && iface.major == 1)
    }
    fn noun(self) -> &'static str {
        match self {
            Self::Folder => "文件夹",
            Self::Program => "程序",
        }
    }
    fn abi(self) -> &'static Abi {
        static FOLDER: OnceLock<Abi> = OnceLock::new();
        static PROGRAM: OnceLock<Abi> = OnceLock::new();
        let (abi, text) = match self {
            Self::Folder => (&FOLDER, include_str!("folder.xir")),
            Self::Program => (&PROGRAM, include_str!("program.xir")),
        };
        abi.get_or_init(|| {
            let (unit, diags) = x_xir::check(text);
            assert!(diags.is_empty(), "{diags:?}");
            let codec = Codec::local(&Decl {
                iface: unit.ifaces[0].clone(),
                types: unit.types.clone(),
            });
            (unit, codec.expect("放行的接口布局有误"))
        })
    }
}

/// 镜像里的接口和类型要和宿主的一致。
pub(super) fn validate(h: &Header, m: &Metadata) -> Result<(), String> {
    for kind in Kind::ALL {
        let mut ports = h.needs.iter().map(|n| &n.iface);
        let Some(iface) = ports.find(|i| i.name == kind.iface()) else {
            continue;
        };
        let (unit, diags) = x_xir::check(&m.info.types);
        if !diags.is_empty() {
            return Err(format!("{} 的类型表无效", iface.name));
        }
        std::iter::once(iface)
            .chain(ports.filter(|i| i.name == kind.iface()))
            .try_for_each(|i| same_layout(&kind.abi().0, i, &unit.types, &[]))?;
    }
    Ok(())
}

/// 这种依赖要用户另外放行，没有放行时新版本要了也用不上。
pub(in crate::runtime) fn user_given(iface: &IfaceInfo) -> bool {
    Kind::of(iface).is_some()
}

/// 这种依赖由人放行，说明时怎么称呼。
pub(in crate::runtime) fn granted_noun(iface: &IfaceInfo) -> Option<&'static str> {
    let project = || project::provides(iface).then_some("项目");
    Kind::of(iface).map(Kind::noun).or_else(project)
}

enum What {
    Folder(Folder),
    Program(Arc<Program>),
}
impl What {
    fn open(allow: Allow) -> Result<Self, String> {
        Ok(match allow {
            Allow::Folder { dir, can_write } => Self::Folder(Folder::open(&dir, can_write)?),
            Allow::Program(path) => Self::Program(Arc::new(Program::open(&path)?)),
        })
    }
    fn kind(&self) -> Kind {
        match self {
            Self::Folder(_) => Kind::Folder,
            Self::Program(_) => Kind::Program,
        }
    }
    fn place(&self) -> String {
        match self {
            Self::Folder(f) => f.place(),
            Self::Program(p) => p.place(),
        }
    }
}

struct Grant {
    strand: String,
    key: String,
    /// 已经收回，用着它的线正在停下。撤销效应时还能用。
    leaving: bool,
    site: Arc<Site>,
}

pub(super) struct Site {
    id: StrandId,
    what: What,
    turns: Arc<Semaphore>,
}

#[derive(Default)]
pub(in crate::runtime) struct Allowed(Vec<Grant>);

impl Allowed {
    fn find(&mut self, strand: &str, key: &str) -> Option<&mut Grant> {
        let mut all = self.0.iter_mut();
        all.find(|g| !g.leaving && g.strand == strand && g.key == key)
    }
    /// 这个依赖现在由哪一次放行提供。
    pub(in crate::runtime) fn serves(&self, strand: &str, need: &Need) -> Option<StrandId> {
        let mut all = self.0.iter();
        let hit = all.find(|g| !g.leaving && g.strand == strand && g.key == need.key)?;
        (Kind::of(&need.iface) == Some(hit.site.what.kind())).then_some(hit.site.id)
    }
    /// 放行给这根线的文件夹。
    fn folders(&self, strand: &str) -> Vec<Folder> {
        let mine = self.0.iter().filter(|g| g.strand == strand);
        mine.filter_map(|g| match &g.site.what {
            What::Folder(f) => Some(f.clone()),
            What::Program(_) => None,
        })
        .collect()
    }
}

/// 放行了但是用不上的原因。
enum Unused {
    /// 还没有这根线，或者它没有这个依赖。以后的版本可能有。
    Absent(String),
    Unfit(String),
}
impl Unused {
    fn why(self) -> String {
        match self {
            Self::Absent(why) | Self::Unfit(why) => why,
        }
    }
}

impl Inner {
    /// 能不能把它放行给这个依赖。
    fn takes(&self, strand: &str, key: &str, kind: Kind) -> Result<(), Unused> {
        let mut all = self.strands.values();
        let f = all.find(|f| !f.retired && f.name == strand);
        let f = f.ok_or_else(|| Unused::Absent(format!("没有线 {strand}")))?;
        let need = f.needs.iter().find(|n| n.key == key);
        let need = need.ok_or_else(|| Unused::Absent(format!("{strand} 没有依赖 {key}")))?;
        let iface = &need.iface;
        if Kind::of(iface) != Some(kind) {
            return Err(Unused::Unfit(format!(
                "{strand} 的依赖 {key} 是 {}@{}，不是{}（{}@1）",
                iface.name,
                iface.major,
                kind.noun(),
                kind.iface()
            )));
        }
        if !f.waits() {
            return Err(Unused::Unfit(format!(
                "{strand} 是旧格式的镜像，要重新编译"
            )));
        }
        Ok(())
    }
    /// 线拆掉了，没有新版本替它：它的依赖 `needs` 以外、提前记下的都不要了。
    pub(in crate::runtime) fn forget_early(&mut self, strand: &str, needs: &[Need]) {
        let mut rest = self.strands.values();
        if !rest.any(|f| !f.retired && f.name == strand) {
            let has = |g: &Grant| needs.iter().any(|n| n.key == g.key);
            self.allowed.0.retain(|g| g.strand != strand || has(g));
        }
    }
    /// 宿主自己的数据，在放行的文件夹里也不给线。
    fn own_places(&self) -> Vec<PathBuf> {
        let store = self.store.as_ref().map(|s| s.dir().to_owned());
        let versions = self.versions.iter().flat_map(|v| v.files());
        versions.chain(store).collect()
    }
}

impl Runtime {
    /// 把一个文件夹或者程序放行给全名是 `strand` 的线的依赖 `key`。换上新版本以后仍然有效。
    /// 同一个依赖已经放行过的，先收回，见 [`Runtime::disallow`]。
    /// `early` 时允许现在还没有这个依赖，先记下，等换成有它的版本。
    /// 织入以前不检查有没有这根线，织入以后用 [`Runtime::unused_allowed`] 查。
    pub fn allow(
        &self,
        strand: &str,
        key: &str,
        allow: Allow,
        early: bool,
        wait: Duration,
    ) -> Result<(), String> {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 62);
        if self.clock.is_virtual() {
            return Err("offline：测试运行时不能放行文件夹和程序，请织入假的提供方".into());
        }
        let what = What::open(allow)?;
        loop {
            let mut st = self.st();
            if !st.strands.is_empty() {
                match st.takes(strand, key, what.kind()) {
                    Err(Unused::Absent(_)) if early => {}
                    fits => fits.map_err(Unused::why)?,
                }
            }
            if st.allowed.find(strand, key).is_some() {
                drop(st);
                self.disallow(strand, key, wait)?;
                continue;
            }
            st.allowed.0.push(Grant {
                strand: strand.into(),
                key: key.into(),
                leaving: false,
                site: Arc::new(Site {
                    id: NEXT.fetch_add(1, Ordering::Relaxed),
                    what,
                    turns: Arc::new(Semaphore::new(AT_ONCE as usize)),
                }),
            });
            break;
        }
        self.wakeups.notify();
        Ok(())
    }

    /// 收回放行，没有放行过也算做成。用着它的线先停下、撤销效应，最多等 `wait`，返回以后不会再碰它。
    pub fn disallow(&self, strand: &str, key: &str, wait: Duration) -> Result<(), String> {
        let end = Instant::now() + wait;
        let left = || end.saturating_duration_since(Instant::now());
        let site = match self.st().allowed.find(strand, key) {
            Some(grant) => {
                grant.leaving = true;
                grant.site.clone()
            }
            None => return Ok(()),
        };
        self.wakeups.notify();
        self.run_until(wait, |rt| !rt.st().relied(site.id));
        // 时间到了还没停下的，以后的调用都按取消处理。
        self.st().allowed.0.retain(|g| g.site.id != site.id);
        let all = async {
            let rest = tokio::time::timeout(left(), site.turns.acquire_many(AT_ONCE)).await;
            site.turns.close();
            rest.is_ok()
        };
        if net::io().block_on(all) {
            return Ok(());
        }
        Err(format!(
            "{strand}.{key} 已经收回，但是 {wait:?} 内 {} 还没有用完",
            site.what.place()
        ))
    }

    /// 没有用上的放行：线的全名和原因。`all` 是连现在还没有这根线、这个依赖的也算上。
    pub fn unused_allowed(&self, all: bool) -> Vec<(String, String)> {
        let st = self.st();
        let mut unused = vec![];
        for g in &st.allowed.0 {
            let kind = g.site.what.kind();
            let woven = st.strands.values().any(|f| f.name == g.strand);
            let why = match st.takes(&g.strand, &g.key, kind) {
                Ok(()) => continue,
                // 可能是以后才插入的线。
                Err(_) if !woven && st.manage.plugins.expected() => continue,
                Err(Unused::Absent(_)) if !all => continue,
                Err(e) => e.why(),
            };
            let why = format!("放行的{}没有用上：{why}", kind.noun());
            unused.push((g.strand.clone(), why));
        }
        unused
    }
}

/// 一次调用的结果。
enum Reply {
    /// 按布局写给线的字节。
    Done(Vec<u8>),
    Cancelled,
    /// 线自己写错了，要断线。
    Broken(String),
}
impl Reply {
    fn text(s: &str) -> Self {
        let mut out = Output::default();
        out.string(s);
        Self::Done(out.0)
    }
}

impl Call<'_> {
    /// 这个依赖现在是用户放行的东西时，返回它。
    pub(super) fn allowed(&self, port: usize) -> Option<Arc<Site>> {
        let key = self.vm.spec.needs.get(port)?;
        let st = self.vm.st();
        let id = Self::bound(st.strands.get(&self.vm.id)?, key)?;
        let mut all = st.allowed.0.iter();
        all.find(|g| g.site.id == id).map(|g| g.site.clone())
    }

    pub(super) async fn use_allowed(
        &mut self,
        site: Arc<Site>,
        port: usize,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        let kind = site.what.kind();
        let codec = &kind.abi().1;
        let Some((input, output)) = codec.calls.get(member).filter(|_| !act) else {
            return Err(format!("{} 没有这个成员", kind.iface()));
        };
        let mem = guard::copy_in(args, input.size).ok_or("参数地址无效")?;
        let reply = match kind {
            Kind::Folder => self.files(site, member, input, mem).await?,
            Kind::Program => self.run_program(site, member, input, mem).await?,
        };
        match reply {
            Reply::Done(data) => {
                copy_out(ret, &codec.decode(output, data, &self.temp)?)?;
                Ok(0)
            }
            Reply::Cancelled => Ok(1),
            Reply::Broken(why) => {
                let why = format!("依赖 {}：{why}", self.vm.spec.needs[port]);
                self.vm.fault(why.clone());
                Err(why)
            }
        }
    }

    /// 排队，取消或者收回时为空。
    async fn turn(&mut self, site: &Site) -> Option<OwnedSemaphorePermit> {
        let turn = site.turns.clone().acquire_owned();
        self.stop.until(turn).await?.ok()
    }
}
