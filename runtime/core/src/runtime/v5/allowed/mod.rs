//! 用户放行的文件夹（spec/fs.md）。放行就是来了一个提供方，收回就是它走了，每次放行有自己的编号。
use super::*;
use codec::{Codec, Slot};
use std::sync::OnceLock;
use tokio::sync::Semaphore;
use wire::Asked;
use x_files::{Error, Folder};
use x_xir::wire::Decl;
mod wire;

const FOLDER: &str = "std.fs.Folder";
/// 一个文件夹同时做几件事，别的排队。
const AT_ONCE: u32 = 8;

fn host() -> &'static (x_xir::Unit, Codec) {
    static ABI: OnceLock<(x_xir::Unit, Codec)> = OnceLock::new();
    ABI.get_or_init(|| {
        let (unit, diags) = x_xir::check(include_str!("folder.xir"));
        assert!(diags.is_empty(), "{diags:?}");
        let codec = Codec::local(&Decl {
            iface: unit.ifaces[0].clone(),
            types: unit.types.clone(),
        });
        (unit, codec.expect("std.fs 的布局有误"))
    })
}

/// 镜像里的接口和类型要和宿主的一致。
pub(super) fn validate(h: &Header, m: &Metadata) -> Result<(), String> {
    let mut ports = h
        .needs
        .iter()
        .map(|n| &n.iface)
        .filter(|i| i.name == FOLDER);
    let Some(iface) = ports.next() else {
        return Ok(());
    };
    let (unit, diags) = x_xir::check(&m.info.types);
    if !diags.is_empty() {
        return Err("std.fs 的类型表无效".into());
    }
    std::iter::once(iface)
        .chain(ports)
        .try_for_each(|i| same_layout(&host().0, i, &unit.types, &[]))
}

/// 这种依赖要用户另外放行，没有放行时新版本要了也用不上。
pub(in crate::runtime) fn user_given(iface: &IfaceInfo) -> bool {
    iface.name == FOLDER && iface.major == 1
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
    folder: Folder,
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
        user_given(&need.iface).then_some(hit.site.id)
    }
}

impl Inner {
    /// 能不能把文件夹放行给这个依赖。
    fn takes_folder(&self, strand: &str, key: &str) -> Result<(), String> {
        let mut all = self.strands.values();
        let f = all.find(|f| !f.retired && f.name == strand);
        let f = f.ok_or_else(|| format!("没有线 {strand}"))?;
        let need = f.needs.iter().find(|n| n.key == key);
        let need = need.ok_or_else(|| format!("{strand} 没有依赖 {key}"))?;
        let iface = &need.iface;
        if !user_given(iface) {
            return Err(format!(
                "{strand} 的依赖 {key} 是 {}@{}，不是 {FOLDER}@1，不能放行文件夹",
                iface.name, iface.major
            ));
        }
        if !f.waits() {
            return Err(format!("{strand} 是旧格式的镜像，用不了文件夹，要重新编译"));
        }
        Ok(())
    }
    /// 宿主自己的数据，在放行的文件夹里也不给线。
    fn own_places(&self) -> Vec<PathBuf> {
        let store = self.store.as_ref().map(|s| s.dir().to_owned());
        let versions = self.versions.iter().flat_map(|v| v.files());
        versions.chain(store).collect()
    }
}

impl Runtime {
    /// 把一个文件夹放行给全名是 `strand` 的线的依赖 `key`，`can_write` 是能不能写。
    /// 同一个依赖已经放行过的，先收回，见 [`Runtime::disallow`]。换上新版本以后仍然有效。
    /// 织入以前不检查有没有这根线，织入以后用 [`Runtime::unused_folders`] 查。
    pub fn allow_folder(
        &self,
        strand: &str,
        key: &str,
        dir: &Path,
        can_write: bool,
        wait: Duration,
    ) -> Result<(), String> {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 62);
        if self.clock.is_virtual() {
            return Err("offline：测试运行时不能放行文件夹，请织入假的提供方".into());
        }
        let folder = Folder::open(dir, can_write)?;
        loop {
            let mut st = self.st();
            if !st.strands.is_empty() {
                st.takes_folder(strand, key)?;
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
                    folder,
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
        // 时间到了还没停下的，以后的读写都按取消处理。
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
            "{strand}.{key} 已经收回，但是 {} 里有一次读写 {wait:?} 内还没有做完",
            site.folder.place()
        ))
    }

    /// 没有用上的放行，各是什么原因。
    pub fn unused_folders(&self) -> Vec<(String, String)> {
        let st = self.st();
        let all = st.allowed.0.iter();
        all.filter_map(|g| {
            let why = st.takes_folder(&g.strand, &g.key).err()?;
            Some((g.strand.clone(), format!("放行的文件夹没有用上：{why}")))
        })
        .collect()
    }
}

impl Call<'_> {
    /// 这个依赖现在是用户放行的文件夹时，返回它。
    pub(super) fn allowed(&self, port: usize) -> Option<Arc<Site>> {
        let key = self.vm.spec.needs.get(port)?;
        let st = self.vm.st();
        let id = Self::bound(st.strands.get(&self.vm.id)?, key)?;
        let mut all = st.allowed.0.iter();
        all.find(|g| g.site.id == id).map(|g| g.site.clone())
    }

    pub(super) async fn folder(
        &mut self,
        site: Arc<Site>,
        port: usize,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        let codec = &host().1;
        let (input, output) = codec.calls.get(member).ok_or("std.fs 的成员越界")?;
        if act {
            return Err("std.fs 没有 act 成员".into());
        }
        let mem = guard::copy_in(args, input.size).ok_or("std.fs 的参数地址无效")?;
        let reply = |data: Vec<u8>| -> Result<u64, String> {
            copy_out(ret, &codec.decode(output, data, &self.temp)?)?;
            Ok(0)
        };
        let data = match codec.encode(input, mem.clone()) {
            Ok(data) => data,
            Err(_) => return reply(wire::answer(&Err(Error::TooLarge(path(input, mem))))),
        };
        let asked = wire::request(member, &data).ok_or("std.fs 的参数无效")?;
        drop(data);
        let request = match asked {
            Ok(Asked::Place) => return reply(wire::text(&site.folder.place())),
            Ok(Asked::CanWrite) => return reply(vec![site.folder.can_write().into()]),
            Ok(Asked::Files(request)) => request,
            Err(why) => {
                let why = format!("依赖 {}：{why}", self.vm.spec.needs[port]);
                self.vm.fault(why.clone());
                return Err(why);
            }
        };
        let Some(Ok(turn)) = self.stop.until(site.turns.clone().acquire_owned()).await else {
            return Ok(1);
        };
        let own = self.vm.st().own_places();
        let changes = request.changes();
        let mut work = net::io().spawn_blocking(move || {
            let _turn = turn;
            let own: Vec<_> = own.iter().filter_map(|p| real(p)).collect();
            site.folder.perform(request, &own)
        });
        let answer = match self.stop.until(&mut work).await {
            Some(answer) => answer,
            // 已经开始写就写完，照实返回，这样写好的能撤销。
            None if changes => work.await,
            None => return Ok(1),
        };
        let answer = answer.unwrap_or_else(|e| Err(Error::Failed(format!("宿主出错：{e}"))));
        reply(wire::answer(&answer))
            .or_else(|_| reply(wire::answer(&Err(Error::Failed("结果太大".into())))))
    }
}

/// 只读出第一个参数。
fn path(input: &Slot, mem: Vec<u8>) -> String {
    let path = host().1.encode(&input.first(), mem);
    let path = path.ok().and_then(|p| bytes::Input::new(&p).string());
    path.unwrap_or_default()
}

/// 解析过链接的位置。文件可以还不存在。
fn real(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().or_else(|| {
        let dir = match path.parent()? {
            d if d.as_os_str().is_empty() => Path::new("."),
            d => d,
        };
        Some(dir.canonicalize().ok()?.join(path.file_name()?))
    })
}
