//! 由宿主提供的 `std.project.Project@1`。放行的线把宿主当作一直都在的提供方。
use super::*;
use crate::child::Stop as Halt;
use crate::project::{Failure, Opened, Project};
use codec::Codec;
use x_xir::wire::Decl;
mod wire;

const IFACE: &str = "std.project.Project";

fn host() -> &'static (x_xir::Unit, Codec) {
    static ABI: std::sync::OnceLock<(x_xir::Unit, Codec)> = std::sync::OnceLock::new();
    ABI.get_or_init(|| {
        let (unit, diags) = x_xir::check(include_str!("layout.xir"));
        assert!(diags.is_empty(), "{diags:?}");
        let codec = Codec::new(&Decl {
            iface: unit.ifaces[0].clone(),
            types: unit.types.clone(),
        });
        (
            unit,
            codec.expect("the project interface has the wrong layout"),
        )
    })
}

/// 镜像里的接口和类型要和宿主的一致。
pub(super) fn validate(h: &Header, m: &Metadata) -> Result<(), String> {
    let mut ports = h.needs.iter().map(|n| &n.iface).filter(|i| i.name == IFACE);
    let Some(iface) = ports.next() else {
        return Ok(());
    };
    let (unit, diags) = x_xir::check(&m.info.types);
    if !diags.is_empty() {
        return Err("invalid type table of the project interface".into());
    }
    let expected = &host().0;
    std::iter::once(iface)
        .chain(ports)
        .try_for_each(|i| same_layout(expected, i, &unit.types, &[]))
}

struct Grant {
    strand: String,
    key: String,
    site: Arc<Site>,
}

/// 一个项目，和正在做的那件事。
pub(super) struct Site {
    project: Opened,
    turn: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
pub(in crate::runtime) struct Projects(Vec<Grant>);

impl Projects {
    fn find(&self, strand: &str, key: &str) -> Option<&Arc<Site>> {
        let hit = self.0.iter().find(|g| g.strand == strand && g.key == key);
        hit.map(|g| &g.site)
    }
    /// 宿主是否向这根线提供这个依赖。
    pub(in crate::runtime) fn serves(&self, strand: &str, need: &Need) -> bool {
        provides(&need.iface) && self.find(strand, &need.key).is_some()
    }
}

pub(in crate::runtime) fn provides(iface: &IfaceInfo) -> bool {
    iface.name == IFACE && iface.major == 1
}

impl Runtime {
    /// 放行：全名是 `strand` 的线通过依赖 `key` 改这个项目。默认不放行，可以多次调用。
    /// 线因此能改写项目里的源码，并让宿主运行其中的测试。换上新版本要另外放行。
    pub fn allow_project(
        &mut self,
        strand: &str,
        key: &str,
        project: Project,
    ) -> Result<(), String> {
        if strand.is_empty() || key.is_empty() {
            return Err(
                "a project grant needs the full name of the strand and the dependency name".into(),
            );
        }
        if self.clock.is_virtual() {
            return Err("offline: the test runtime cannot change a project".into());
        }
        let project = project.open()?;
        let mut st = self.st();
        if !st.strands.is_empty() {
            return Err("a project must be granted before weaving".into());
        }
        if st.projects.find(strand, key).is_some() {
            return Err(format!("{strand}.{key} already has a project"));
        }
        // 几根线改同一个项目时也要排队。
        let same = st.projects.0.iter().map(|g| &g.site);
        let turn = same
            .filter(|s| s.project.root == project.root)
            .map(|s| s.turn.clone())
            .next()
            .unwrap_or_default();
        st.projects.0.push(Grant {
            strand: strand.into(),
            key: key.into(),
            site: Arc::new(Site { project, turn }),
        });
        Ok(())
    }
}

/// 调用不再等结果时，结束正在运行的 `x`。写文件不受影响，已经开始就写完。
struct Cancel(Arc<Halt>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.now()
    }
}

impl Call<'_> {
    /// 这个依赖现在由宿主提供时，返回对应的项目。
    pub(super) fn site(&self, port: usize) -> Option<Arc<Site>> {
        let key = self.vm.spec.needs.get(port)?;
        let st = self.vm.st();
        let f = st.strands.get(&self.vm.id)?;
        if Self::bound(f, key) != Some(membrane::HOST) {
            return None;
        }
        st.projects.find(&f.name, key).cloned()
    }

    pub(super) async fn project(
        &mut self,
        site: Arc<Site>,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        let codec = &host().1;
        let (input, output) = codec
            .calls
            .get(member)
            .ok_or("project interface member out of bounds")?;
        if act {
            return Err("the project interface has no `act` member".into());
        }
        let mem = guard::copy_in(args, input.size)
            .ok_or("invalid argument address for the project interface")?;
        let failed = |why: &str| Err(Failure::Failed(why.into()));
        let answer = match codec.encode(input, mem) {
            Ok(data) => {
                let request = wire::request(member, &data)
                    .ok_or("invalid argument for the project interface")?;
                let Some(turn) = self.stop.until(site.turn.clone().lock_owned()).await else {
                    return Ok(1);
                };
                let cancel = Cancel(Arc::default());
                let halt = cancel.0.clone();
                let mut work = net::io().spawn_blocking(move || {
                    let _turn = turn;
                    site.project.perform(request, &halt)
                });
                let Some(answer) = self.stop.until(&mut work).await else {
                    // 等它结束、清理完，线拆出以后就不会再有东西动这个项目。
                    cancel.0.now();
                    let _ = work.await;
                    return Ok(1);
                };
                answer.unwrap_or_else(|e| failed(&format!("host error: {e}")))
            }
            Err(_) => failed("too much content in one change"),
        };
        let decode = |answer| codec.decode(output, wire::answer(&answer), &self.temp);
        let bytes = decode(answer).or_else(|_| decode(failed("the result is too large")))?;
        copy_out(ret, &bytes)?;
        Ok(0)
    }
}
