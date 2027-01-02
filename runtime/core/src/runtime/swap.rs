//! 换掉自己（xir.md 7.6）。宿主操作只检查和登记，调用成功以后由编排线程换线。
use super::*;
use std::path::Component;
use std::task::Waker;

/// 请求和失败原因放在状态锁之外。撤销账本时直接作废请求，不用再取状态锁。
pub(super) type Slot = Arc<Mutex<Swap>>;

#[derive(Default)]
pub(super) struct Swap {
    request: Request,
    /// 最近一次换自己失败的原因。
    failure: Option<String>,
}

#[derive(Default)]
enum Request {
    #[default]
    None,
    /// 正在检查，先占住位置。
    Checking,
    /// 已登记，等这次调用成功。
    Staged(Prepared),
    /// 调用已经成功，等编排线程来换。
    Ready(Prepared),
}

impl Swap {
    pub(super) fn slot(failure: Option<String>) -> Slot {
        Arc::new(Mutex::new(Self {
            failure,
            ..Default::default()
        }))
    }
    pub(super) fn ready(&self) -> bool {
        matches!(self.request, Request::Ready(_))
    }
    /// 已登记的请求作废时，上次的原因还要能读到，所以登记期间只是不显示。
    pub(super) fn failure(&self) -> Option<String> {
        match self.request {
            Request::Staged(_) | Request::Ready(_) => None,
            _ => self.failure.clone(),
        }
    }
}

/// 已经拆出、还不能解除映射的镜像，见 [`Lineage::lease`]。
pub(super) struct Leased {
    pub(super) id: StrandId,
    pub(super) name: String,
    pub(super) lib: Image,
    pub(super) lease: Arc<()>,
}
// 镜像只有这一个主人，可以在线程间移交。
unsafe impl Send for Leased {}

/// 换线和退回时跟着线走的记录。
#[derive(Default, Clone)]
pub(super) struct Lineage {
    pub(super) former: Former,
    /// 启动时给的镜像的摘要。
    pub(super) start: Option<String>,
    pub(super) failure: Option<String>,
    /// 交给宿主的调用结果、遍历过它的调用各持一份。结果里的字符串常量指向镜像，放掉以前不能卸载。
    pub(super) lease: Arc<()>,
}

impl Lineage {
    /// 现在编号是 `now` 的线第一次织入时的编号。换多少次版本都不变。
    pub(super) fn root(&self, now: StrandId) -> StrandId {
        self.former.first().unwrap_or(now)
    }
}

/// 用过的编号，按先后排列。每次换版本都多一个，而且要整份复制，所以隔得一样远的记成一段：
/// 反复换同一根线、轮流换几根线时，不会越记越长；
/// 没有规律地换几根线时还是会。
#[derive(Default, Clone)]
pub(super) struct Former(Vec<Run>);

#[derive(Clone, Copy)]
struct Run {
    first: StrandId,
    step: u64,
    count: u64,
}

impl Former {
    /// `id` 比以前的都大。
    pub(super) fn push(&mut self, id: StrandId) {
        if let Some(run) = self.0.last_mut() {
            if run.count == 1 {
                run.step = id - run.first;
            }
            if id == run.first + run.step * run.count {
                run.count += 1;
                return;
            }
        }
        self.0.push(Run {
            first: id,
            step: 1,
            count: 1,
        })
    }
    pub(super) fn contains(&self, id: &StrandId) -> bool {
        self.0.iter().any(|run| {
            let past = id.checked_sub(run.first);
            past.is_some_and(|n| n % run.step == 0 && n / run.step < run.count)
        })
    }
    fn first(&self) -> Option<StrandId> {
        self.0.first().map(|run| run.first)
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// 记在调用账本里的请求。没有提交就被丢弃，表示请求作废。
pub(super) struct Ticket(Option<Slot>);

impl Ticket {
    fn reserve(slot: &Slot) -> Option<Self> {
        let mut s = slot.lock().unwrap();
        if !matches!(s.request, Request::None) {
            return None;
        }
        s.request = Request::Checking;
        Some(Self(Some(slot.clone())))
    }
    fn stage(&self, image: Prepared) {
        self.0.as_ref().unwrap().lock().unwrap().request = Request::Staged(image);
    }
    pub(super) fn commit(mut self) {
        let slot = self.0.take().unwrap();
        let mut s = slot.lock().unwrap();
        if let Request::Staged(image) = std::mem::take(&mut s.request) {
            s.request = Request::Ready(image);
            s.failure = None;
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(slot) = self.0.take() {
            let request = std::mem::take(&mut slot.lock().unwrap().request);
            drop(request);
        }
    }
}

/// 没有换成的原因，对应 `host.reweave`、`host.replace` 的非零结果。
pub(super) enum Refusal {
    Denied,
    Missing,
    Image(String),
    Conflict(String),
    Busy,
    /// 换了，但新版本没起来，已经退回。
    Failed(String),
    /// 权限变多，没有得到同意。
    Rejected,
}

impl Refusal {
    /// 交给线的代码和原因。
    pub(super) fn code(self) -> (u32, Option<String>) {
        match self {
            Self::Denied => (1, None),
            Self::Missing => (2, None),
            Self::Image(msg) => (3, Some(msg)),
            Self::Conflict(msg) => (4, Some(msg)),
            Self::Busy => (5, None),
            Self::Failed(msg) => (6, Some(msg)),
            Self::Rejected => (7, None),
        }
    }
    pub(super) fn describe(&self) -> String {
        match self {
            Self::Denied => "the host did not allow it".into(),
            Self::Missing => "cannot find the image".into(),
            Self::Busy => "another request is already in progress".into(),
            Self::Rejected => "the requested permissions were not approved".into(),
            Self::Image(msg) | Self::Conflict(msg) | Self::Failed(msg) => msg.clone(),
        }
    }
}

/// 读入并校验镜像。线代码可能已经用掉大半个栈，所以放到单独的线程里做。
pub(super) fn read(images: &Images, file: &Path) -> Result<Prepared, Refusal> {
    let bytes = std::fs::read(file).map_err(|_| Refusal::Missing)?;
    std::thread::scope(|s| {
        x_execution::thread("x-image")
            .spawn_scoped(s, || images.prepare_bytes(&bytes, file))
            .map_err(|e| Reject::Image(format!("the host cannot start a new thread: {e}")))?
            .join()
            .unwrap_or_else(|_| Err("image verification stopped unexpectedly".into()))
    })
    .map_err(|e| match e {
        Reject::Image(msg) => Refusal::Image(msg),
        Reject::Assembly(msg) => Refusal::Conflict(msg),
    })
}

/// 只接受用 `/` 分隔的相对路径，结果仍须落在放行的目录里（解析链接以后）。
pub(super) fn locate(roots: &[PathBuf], path: &str) -> Result<PathBuf, Refusal> {
    let plain = !path.contains(['\\', ':', '\0'])
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if roots.is_empty() || path.is_empty() || !plain {
        return Err(Refusal::Denied);
    }
    let mut refusal = Refusal::Missing;
    for root in roots {
        match root.join(path).canonicalize() {
            Ok(file) if file.starts_with(root) => return Ok(file),
            Ok(_) => refusal = Refusal::Denied,
            Err(_) => {}
        }
    }
    Err(refusal)
}

/// 检查新镜像并登记。调用方把得到的凭据记进账本。
pub(super) fn request(
    inner: &Arc<Mutex<Inner>>,
    id: StrandId,
    path: &str,
) -> Result<Ticket, Refusal> {
    let (slot, images, roots, name) = {
        let st = Locked::new(inner);
        let f = st.strands.get(&id).ok_or(Refusal::Denied)?;
        (
            f.swap.clone(),
            st.images.clone(),
            st.reweave_from.clone(),
            f.name.clone(),
        )
    };
    let file = locate(&roots, path)?;
    let ticket = Ticket::reserve(&slot).ok_or(Refusal::Busy)?;
    let prepared = read(&images, &file)?;
    if prepared.header.name != name {
        return Err(Refusal::Image(format!(
            "the image has strand {}, not {name}",
            prepared.header.name
        )));
    }
    {
        let st = Locked::new(inner);
        let f = st.strands.get(&id).ok_or(Refusal::Denied)?;
        st.admit_final(&[prepared.node()], &HashSet::from([id]))
            .and_then(|()| v5::keep::check(f, &prepared.plan))
            .map_err(Refusal::Conflict)?;
    }
    ticket.stage(prepared);
    Ok(ticket)
}

impl Inner {
    /// 这个编号的线是否正在换，暂时不在表里。
    pub(super) fn in_transit(&self, id: StrandId) -> bool {
        self.replacing.iter().any(|m| m.ids.contains(&id))
            || self.txns.iter().any(|t| {
                t.members.contains(&id)
                    || t.fallbacks
                        .iter()
                        .any(|(old, p)| *old == id || p.lineage.former.contains(&id))
            }) && !self
                .strands
                .values()
                .any(|f| f.lineage.former.contains(&id))
    }

    /// 可以开始换的线。还没有结果的事务里的成员先等事务结束。
    fn next_swap(&self, skip: &HashSet<StrandId>) -> Option<StrandId> {
        self.strands
            .iter()
            .find(|(id, f)| {
                f.wants_swap()
                    && !skip.contains(id)
                    && !self.txns.iter().any(|t| t.members.contains(id))
            })
            .map(|(id, _)| *id)
    }

    /// 不再用的镜像，调用结果可能还在宿主或者别的线手里。放掉以后再解除映射。
    pub(super) fn close_released(&mut self, force: bool) {
        let mut i = 0;
        while i < self.leased.len() {
            if force || Arc::strong_count(&self.leased[i].lease) == 1 {
                let Leased { id, name, lib, .. } = self.leased.remove(i);
                self.events.push(Event::Removed {
                    id,
                    name,
                    unmapped: Some(lib.close()),
                });
            } else {
                i += 1;
            }
        }
    }

    /// 新版本没能激活的原因，交给退回的旧版本读。
    pub(super) fn why_inactive(&self, id: StrandId) -> String {
        let what = self.version(id);
        let Some(f) = self.strands.get(&id) else {
            return format!("{what} was removed before it was activated");
        };
        if let Some(cause) = f.faulted.as_ref().or(f.cause.as_ref()) {
            return cause.clone();
        }
        let missing = self.missing(id);
        if missing.is_empty() {
            format!("{what} did not activate")
        } else {
            format!("{what} is missing dependency {}", missing.join(", "))
        }
    }

    /// 说明原因时怎么称呼它：换上的是新版本，插入的是线。
    pub(super) fn version(&self, id: StrandId) -> &'static str {
        match self.strands.get(&id) {
            Some(f) if f.lineage.former.is_empty() => "the strand",
            _ => "the new version",
        }
    }
}

impl Inner {
    /// 还没有着落的必需依赖。
    pub(super) fn lacking(&self, id: StrandId) -> impl Iterator<Item = &Need> {
        self.strands[&id].needs.iter().filter(move |n| {
            !n.optional
                && self.provider_of(&n.key, id).is_none()
                && !self.serves_net(id, n)
                && self.offers(id, n).is_none()
        })
    }
    pub(super) fn missing(&self, id: StrandId) -> Vec<String> {
        let f = &self.strands[&id];
        self.lacking(id)
            .map(|n| format!("{} ({}@{})", n.key, n.iface.name, n.iface.major))
            .chain(f.plan.membranes.iter().filter_map(|m| m.missing()))
            .collect()
    }
}

impl Strand {
    /// 退回时要接着用的记录。
    pub(super) fn lineage(&self) -> Lineage {
        Lineage {
            failure: self.swap.lock().unwrap().failure.clone(),
            ..self.lineage.clone()
        }
    }
    pub(super) fn wants_swap(&self) -> bool {
        self.state == State::Active
            && !self.retired
            && self.faulted.is_none()
            && self.swap.lock().unwrap().ready()
    }
}

impl Runtime {
    /// 放行一个目录：线可以换成这里面的镜像。默认不放行，可以多次调用。
    /// 织入镜像等于运行其中的任意机器码，目录的写权限要和宿主程序一样管好。
    pub fn allow_reweave(&mut self, dir: &Path) -> Result<(), String> {
        let dir = self.replacement_root(dir)?;
        self.st().reweave_from.push(dir);
        Ok(())
    }

    /// 检查要放行的目录，返回它的真实路径。
    pub(super) fn replacement_root(&self, dir: &Path) -> Result<PathBuf, String> {
        if self.clock.is_virtual() {
            return Err(
                "offline: the test runtime cannot grant a directory for replacement images".into(),
            );
        }
        if !self.st().strands.is_empty() {
            return Err("the directory for replacement images must be set before weaving".into());
        }
        dir.canonicalize()
            .ok()
            .filter(|d| d.is_dir())
            .ok_or_else(|| {
                format!(
                    "the directory for replacement images does not exist: {}",
                    dir.display()
                )
            })
    }

    /// 线现在的编号。换线和退回旧版本都会改变编号，`id` 可以是它以前的任何一个编号。
    pub fn current(&self, id: StrandId) -> Option<StrandId> {
        let st = self.st();
        // 旧的已经拆下、新的还没装上时，编号暂时没有对应的线，但它还在。
        if st.strands.contains_key(&id) || st.in_transit(id) {
            return Some(id);
        }
        st.strands
            .iter()
            .find(|(_, f)| f.lineage.former.contains(&id))
            .map(|(id, _)| *id)
    }

    /// 执行已经提交的换线请求。HTTP 请求要先做完，等它们的时候不能拿着编排锁，
    /// 所以嵌套在其他编排操作里时留给下一次推进。
    pub(super) fn swap_ready(&self) {
        {
            let st = self.st();
            if !st.manage.waiting() && !st.strands.values().any(Strand::wants_swap) {
                return;
            }
        }
        if self.orch.held() {
            self.wakeups.notify();
            return;
        }
        let mut skip = HashSet::new();
        loop {
            let Some(id) = self.st().next_swap(&skip) else {
                break;
            };
            if !self.fire_own(id, Strand::wants_swap) || !self.swap(id) {
                skip.insert(id);
            }
            self.advance(true);
        }
        self.replace_ready();
    }

    /// 换线会丢掉没触发的动作，所以先执行本线的。别的激活可能一直挂起，这里不等全局静止。
    pub(super) fn fire_own(&self, id: StrandId, wanted: impl Fn(&Strand) -> bool) -> bool {
        let _orch = self.orch.lock();
        let free = Waker::from(self.wakeups.clone());
        loop {
            let (calls, sequence) = {
                let st = self.st();
                let Some(f) = st.strands.get(&id).filter(|f| wanted(f)) else {
                    return false;
                };
                let Some((&sequence, _)) = f.quiet.first_key_value() else {
                    return true;
                };
                if !st.txns.is_empty() {
                    return false;
                }
                (f.calls.clone(), sequence)
            };
            let Some(_turn) = calls.enter_if_free(&free) else {
                return false;
            };
            self.fire(id, sequence);
        }
    }

    /// 重新预检，然后走普通换线的步骤。返回 false 表示这次还不能换。
    fn swap(&self, id: StrandId) -> bool {
        {
            let mut st = self.st();
            let leaving = st.depart([id], vec![]);
            let clear = leaving.clear(&Waker::from(self.wakeups.clone()));
            if let Some(f) = st.strands.get_mut(&id) {
                f.leaving = Some(leaving)
            }
            if !clear {
                return false;
            }
        }
        let _route = self.gateway.drain();
        let _orch = self.orch.lock();
        // 等 HTTP 请求做完时可能又登记了动作。
        if !self.fire_own(id, Strand::wants_swap) {
            return false;
        }
        let image = {
            let st = self.st();
            let Some(f) = st.strands.get(&id).filter(|f| f.wants_swap()) else {
                return false;
            };
            let request = std::mem::take(&mut f.swap.lock().unwrap().request);
            match request {
                Request::Ready(image) => image,
                _ => return false,
            }
        };
        let staged = vec![Staged {
            old: Some(id),
            new: Some(image),
        }];
        let Err(msg) = self.apply(staged, HashSet::from([id]), manage::Origin::Own) else {
            return true;
        };
        // 编号没变说明重新预检就没有通过，旧版本没有停过。其余情况在事务退回时记录。
        let mut st = self.st();
        if let Some(f) = st.strands.get_mut(&id) {
            f.swap.lock().unwrap().failure = Some(msg.clone());
            f.leaving = None;
            let name = f.name.clone();
            st.events.push(Event::Rewoven {
                old: id,
                id,
                name,
                error: Some(msg),
            });
        }
        true
    }
}
