//! v5 调用边界。只有线代码在故障保护下运行，返回宿主后再执行撤销。
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::task::Waker;
use x_abi::{v5 as abi, v6};
use x_execution::{Branch, Budget, GroupError};
mod steps;
use steps::{Chain, Stop, Waiting};
use x_execution::scheduler;
pub(super) mod allowed;
mod bytes;
mod codec;
pub(super) mod keep;
mod memory;
mod metadata;
pub(super) mod net;
mod operations;
pub mod places;
mod ports;
pub(super) mod project;
mod pulse;
pub(crate) mod remote;
pub mod testing;
mod tools;
pub use allowed::{
    Allow, Console, Environment, EventWake, LocalDrain, NativeAdapter, Startup, Stdio, Zone,
};
pub use allowed::{Browser, Desktop};
pub use allowed::Identity;
pub use allowed::{Audio,Speech,Recognizer,SpeechService,InputHost,InputPolicy,Shortcut};
pub use allowed::{CaptureTarget,Captured,Consent,Media,MediaBudget,MediaOutput,MediaPortal,Pixels};
pub use allowed::{JobPolicy, JobSupervisor};
pub use allowed::{LocalPort, ViewObject, ViewPolicy};
pub use allowed::{Network, NetworkPort, Service};
use memory::{copy_out, text, Heap, Temps};
pub use metadata::{ImageInfo, ToolPairing};
pub(crate) use metadata::Metadata;
pub use net::Listening;
pub use places::Place;
mod drafts;
pub use drafts::StoredDraft;
pub use tools::ToolOutput;

type Owners = Arc<Mutex<HashMap<u64, Arc<Heap>>>>;

/// 先核对接口字段和版本，绑定后再核对完整类型表。
fn same_interface(host: &x_xir::Unit, iface: &IfaceInfo) -> Result<(), String> {
    let spec = host.ifaces.iter().find(|i| i.name == iface.name);
    let fields = spec.ok_or("the host does not know this interface")?.abi_fields();
    if iface.major != 1
        || fields.len() != iface.fields.len()
        || !fields.iter().zip(&iface.fields).all(|(a, b)| {
            a.name == b.name && a.ty == b.ty && a.size == b.size && a.offset == b.offset
        })
    {
        return Err(format!("interface {} does not match the host ABI", iface.name));
    }
    Ok(())
}

/// `unused` 是镜像里可以没有的类型。
fn same_layout(
    host: &x_xir::Unit,
    iface: &IfaceInfo,
    types: &[x_xir::TypeDecl],
    unused: &[&str],
) -> Result<(), String> {
    same_interface(host, iface)?;
    let used = |t: &&x_xir::TypeDecl| !unused.contains(&t.name.as_str());
    for t in host.types.iter().filter(used) {
        if !types.iter().any(|a| a.name == t.name && a.kind == t.kind) {
            return Err(format!("the layout of {} does not match the host ABI", t.name));
        }
    }
    Ok(())
}

pub(super) struct Instance {
    state: usize,
    heap: Arc<Heap>,
    owners: Owners,
    drafts: drafts::Store,
    alarms: Vec<scheduler::Alarm>,
    ports: HashMap<String, Vec<usize>>,
    pub(super) pending: Journal,
    temporary: Option<Arc<Heap>>,
    pub(super) task: Option<steps::ScopeJob>,
}
impl Instance {
    pub(super) fn new(spec: &Metadata, live: Arc<AtomicUsize>) -> Result<Self, String> {
        let heap = Heap::lasting(live);
        let state = heap.alloc(spec.info.state_size, spec.info.state_align)?;
        Ok(Self {
            state,
            heap,
            drafts: Default::default(),
            alarms: vec![],
            ports: HashMap::new(),
            owners: Default::default(),
            pending: Default::default(),
            temporary: None,
            task: None,
        })
    }
}

#[derive(Default)]
pub(super) struct Journal {
    effects: Effects,
    trials: Vec<(u64, Effects)>,
}
impl Journal {
    fn begin(&mut self) -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mark = NEXT.fetch_add(1, Ordering::Relaxed);
        self.trials.push((mark, std::mem::take(&mut self.effects)));
        mark
    }
    fn end(&mut self, mark: u64, commit: bool) -> Result<(), String> {
        if self.trials.last().map(|t| t.0) != Some(mark) {
            return Err("the undo points of `trial` do not match".into());
        }
        let (_, mut outer) = self.trials.pop().unwrap();
        if commit {
            outer.append(std::mem::take(&mut self.effects))
        }
        self.effects = outer;
        Ok(())
    }
}
impl Drop for Journal {
    fn drop(&mut self) {
        drop(std::mem::take(&mut self.effects));
        while let Some((_, effects)) = self.trials.pop() {
            drop(effects)
        }
    }
}

#[derive(Clone)]
struct Vm {
    clock: scheduler::Clock,
    inner: Arc<Mutex<Inner>>,
    id: StrandId,
    state: usize,
    heap: Arc<Heap>,
    owners: Owners,
    spec: Arc<Metadata>,
}
impl Vm {
    fn resource_owner(&self) -> resources::Owner<'_> {
        resources::Owner {
            instance: &self.inner,
            strand: self.id,
            version: &self.spec,
        }
    }

    fn mono_ns(&self) -> i64 {
        self.clock
            .elapsed_virtual()
            .map_or_else(x_native::time_mono_ns, |d| {
                d.as_nanos().min(i64::MAX as u128) as i64
            })
    }
    fn now_ns(&self) -> i64 {
        self.clock
            .elapsed_virtual()
            .map_or_else(x_native::time_now_ns, |d| {
                (946_684_800_000_000_000_u128 + d.as_nanos()).min(i64::MAX as u128) as i64
            })
    }
    fn get(inner: &Arc<Mutex<Inner>>, id: StrandId) -> Result<Self, String> {
        let st = Locked::new(inner);
        let f = st.strands.get(&id).ok_or("the strand was removed")?;
        let v = f.native.as_ref().ok_or("the v5 instance is not active")?;
        Ok(Self {
            clock: st.clock.clone(),
            inner: inner.clone(),
            id,
            state: v.state,
            heap: v.heap.clone(),
            owners: v.owners.clone(),
            spec: f.plan.native.clone().ok_or("there is no v5 descriptor")?,
        })
    }
    fn st(&self) -> Locked<'_, Inner> {
        Locked::new(&self.inner)
    }
    fn log(&self, msg: String) {
        if let Some(p) = &self.spec.test {
            return p.run.log(msg);
        }
        let mut st = self.st();
        let name = st.name(self.id);
        st.events.push(Event::Log {
            id: self.id,
            name,
            msg,
        });
    }
    fn fault(&self, detail: String) {
        self.fault_at(detail, None)
    }
    fn fault_at(&self, detail: String, at: Option<Place>) {
        let mut st = self.st();
        if let Some(f) = st.strands.get_mut(&self.id) {
            if f.faulted.is_none() {
                f.faulted = Some(detail.clone());
                f.broke = at.clone().map(|at| (detail.clone(), at));
                f.callbacks.close();
                f.calls.close();
                let name = f.name.clone();
                st.events.push(Event::Fault {
                    id: self.id,
                    name,
                    detail,
                    at,
                });
            }
        }
    }
    fn in_image(&self, addr: usize) -> bool {
        let st = self.st();
        let lib = st.strands[&self.id].lib.as_ref();
        lib.is_some_and(|l| l.contains(addr))
    }
    fn check_code(&self, addr: usize) -> Result<(), String> {
        if self.st().strands[&self.id]
            .lib
            .as_ref()
            .is_some_and(|l| l.owns_code(addr))
        {
            Ok(())
        } else {
            Err("the callback address is not in the code of the strand".into())
        }
    }
}

#[derive(Clone, Copy)]
enum Args {
    Step(usize),
    Entry(usize, usize, usize),
    Branch(usize, u64),
}
struct Limit {
    budget: Budget,
    exceeded: AtomicBool,
    stop: Stop,
}
struct Call<'a> {
    vm: Vm,
    /// 当前的临时主人。
    temp: Arc<Heap>,
    temps: Temps,
    /// 给接下来登记的那个逆操作用的主人，登记时交给它。
    keeper: Option<(u64, Arc<Heap>)>,
    journal: Journal,
    branch: Option<&'a Branch>,
    branch_root: bool,
    limits: Vec<Arc<Limit>>,
    waker: Option<Waker>,
    cancelled: bool,
    report: Option<String>,
    error: Option<String>,
    undo: bool,
    transferring: bool,
    stop: Stop,
    waiting: Option<Waiting>,
    holds: usize,
    /// 正在进行的遍历，外层的在前。调用结束时一起松开。
    walks: Vec<walks::Walk>,
    loans: walks::Loans,
    inherited: bool,
    snapshot: Option<usize>,
    group: Option<Arc<Mutex<Effects>>>,
    /// 这次调用打开的连接。`pay`、分支和它共用一份，跨线的调用有自己的。
    lines: net::Lines,
    readers: allowed::Readers,
    delivery: Option<allowed::Delivery>,
    native_delivery: Option<allowed::Turn>,
    /// 等到了、还没有交到程序手里的内容。
    receipt: Option<net::Receipt>,
    /// 已经把连接上的内容交给程序了。
    received: bool,
    _reader: Option<Reader>,
}
type Reader = x_execution::Reader<memory::Block>;

thread_local! {
    // TLS 只在 invoke 的动态范围内有效。跨线调用时保存并恢复外层上下文。
    // 最后一个是 invoke 自己的栈帧里的一个地址：线的代码用的栈都在它下面。
    static CURRENT: std::cell::Cell<(usize, usize, usize)> = const { std::cell::Cell::new((0, 0, 0)) };
    /// 宿主没有受理回调的原因（`ERR_STACK`、`ERR_BAD_CTX`）。线的代码收到以后马上用非法指令停下，
    /// 由 invoke 换成真正的原因。栈快用完时不能分配内存，所以只记错误码。
    static REFUSED: std::cell::Cell<i32> = const { std::cell::Cell::new(OK) };
}

impl<'a> Call<'a> {
    fn new(vm: Vm) -> Self {
        let temp = Heap::new(vm.heap.live.clone());
        Self::with_context(vm, temp, Stop::default())
    }

    // 子调用直接使用继承的临时堆和子取消信号，避免构造后立即丢弃默认值。
    fn with_context(vm: Vm, temp: Arc<Heap>, stop: Stop) -> Self {
        Self {
            _reader: (vm.spec.info.abi_version == v6::VERSION)
                .then(|| vm.heap.enter())
                .flatten(),
            temps: Temps::default(),
            keeper: None,
            stop,
            waiting: None,
            holds: 0,
            walks: vec![],
            loans: Default::default(),
            inherited: false,
            snapshot: None,
            group: None,
            lines: Default::default(),
            readers: Default::default(),
            delivery: None,
            native_delivery: None,
            receipt: None,
            received: false,
            temp,
            vm,
            journal: Default::default(),
            branch: None,
            branch_root: false,
            limits: vec![],
            waker: None,
            cancelled: false,
            report: None,
            error: None,
            undo: false,
            transferring: false,
        }
    }
    fn child(&self, vm: Vm) -> Self {
        let stop = self.stop.child(Some(vm.id));
        Self {
            temps: if self.vm.id == vm.id {
                self.temps.inherit()
            } else {
                Temps::default()
            },
            limits: self.limits.clone(),
            branch: self.branch,
            snapshot: if self.vm.id == vm.id {
                self.snapshot
            } else {
                None
            },
            undo: self.undo,
            ..Self::with_context(vm, self.temp.clone(), stop)
        }
    }
    // 同一提供方的 act 必须在交还队列执行权之前交到账本。
    // pay、trial 和跨线子调用各自保留独立撤销点，成功时才合并。
    fn publish_branch(&mut self) {
        if self.branch_root && self.journal.trials.is_empty() && !self.journal.effects.is_empty() {
            if let Some(group) = &self.group {
                group
                    .lock()
                    .unwrap()
                    .append(std::mem::take(&mut self.journal.effects));
            }
            if let Some(branch) = self.branch {
                branch.append(std::mem::take(&mut self.journal.effects));
            }
        }
    }
    fn finish(mut self) -> Result<Effects, String> {
        if self.holds != 0 {
            return Err("a `hold` was still open when the call returned".into());
        }
        if !self.walks.is_empty() {
            return Err("a walk over `many` was still open when the call returned".into());
        }
        if !self.journal.trials.is_empty() {
            return Err("a `trial` was still open when the call returned".into());
        }
        if !self.temps.closed() {
            return Err("a memory owner was still entered when the call returned".into());
        }
        Ok(std::mem::take(&mut self.journal.effects))
    }
    fn invoke(&mut self, addr: usize, args: Args) -> Result<i32, String> {
        let running = pulse::Running::enter();
        let ptr = running.host();
        let top = &raw const running as usize;
        let prev = CURRENT.with(|c| c.replace((ptr as usize, self as *mut Self as usize, top)));
        REFUSED.with(|r| r.set(OK));
        // 调用地址来自已检查的描述符、接口表或登记时检查过的回调。
        let result = guard::call(|| unsafe {
            match args {
                Args::Step(frame) => std::mem::transmute::<usize, abi::Step>(addr)(ptr, frame),
                Args::Entry(this, a, r) => {
                    std::mem::transmute::<usize, abi::Entry>(addr)(ptr, this, a, r)
                }
                Args::Branch(env, i) => {
                    std::mem::transmute::<usize, abi::Branch>(addr)(ptr, env, i)
                }
            }
        });
        CURRENT.with(|c| c.set(prev));
        let refused = REFUSED.with(|r| r.replace(OK));
        drop(running);
        if self.cancelled {
            return Err(self.report.clone().unwrap_or_else(|| "the call was cancelled".into()));
        }
        if let Some(msg) = self
            .error
            .take()
            .or_else(|| {
                let fault = result.as_ref().err()?;
                Some(match refused {
                    ERR_STACK => "stack overflow".into(),
                    ERR_BAD_CTX => "the host was called outside a running call".into(),
                    _ => fault.describe(),
                })
            })
        {
            // 镜像还映射着，表可以读。
            let trace = result.as_ref().err().map_or(&[][..], |f| &f.trace);
            let places = self.vm.spec.places.as_ref();
            let at = places.and_then(|p| p.find(trace));
            let msg = at.as_ref().map_or(msg.clone(), |at| format!("{at}: {msg}"));
            self.vm.fault_at(msg.clone(), at);
            return Err(msg);
        }
        result.map_err(|f| f.describe())
    }
}

extern "win64" fn dispatch(host: *mut abi::Host, op: u32, buf: *mut abi::Args) -> i32 {
    let Some(_guard) = guard::enter_host() else {
        // 栈快用完的循环照常往下走，结果不能随什么时候来问而变。
        if v6::opcode("loop") == Some(op as usize) {
            pulse::answered();
            return OK;
        }
        REFUSED.with(|r| r.set(ERR_STACK));
        return ERR_STACK;
    };
    let (expected, ctx, top) = CURRENT.with(|c| c.get());
    if expected != host as usize || ctx == 0 {
        REFUSED.with(|r| r.set(ERR_BAD_CTX));
        return ERR_BAD_CTX;
    }
    // 不从线内存读取上下文。传入参数先复制，防止跨越嵌套调用持有线内存借用。
    let call = unsafe { &mut *(ctx as *mut Call<'_>) };
    // 参数平常就在线的代码的栈帧里，这一段栈都已经用过，读写它不会出错。
    let here = &raw const call as usize;
    let on_stack = (buf as usize) > here && buf as usize <= top.saturating_sub(size_of::<abi::Args>());
    let r = (|| {
        if on_stack && buf.is_aligned() {
            let mut a = unsafe { buf.read() };
            if let Some(done) = call.quick(op, &mut a) {
                unsafe { buf.write(a) };
                return done;
            }
        }
        let op =
            v6::operation(call.vm.spec.info.abi_version, op as usize).ok_or("undefined host operation")?;
        if buf.is_null() || !buf.is_aligned() {
            return Err("invalid host argument address".into());
        }
        let mut a = if on_stack {
            unsafe { buf.read() }
        } else {
            guard::probe(|| unsafe { buf.read_volatile() }).map_err(|_| "cannot read the host arguments")?
        };
        call.operation(op, &mut a)?;
        call.publish_branch();
        if on_stack {
            unsafe { buf.write(a) }
        } else if !unsafe { guard::write_out(buf, a) } {
            return Err("cannot write the host return value".into());
        }
        Ok(())
    })();
    match r {
        Err(msg) => {
            call.error = Some(msg);
            ERR_FAULT
        }
        Ok(()) if call.cancelled => ERR_UNAVAILABLE,
        Ok(()) => OK,
    }
}

impl Runtime {
    pub(super) fn run_v5_step(
        &self,
        id: StrandId,
        entry: usize,
        frame: usize,
    ) -> (i32, Option<StrandId>) {
        let Ok(vm) = Vm::get(&self.inner, id) else {
            return (ERR_FAULT, Some(id));
        };
        if vm.spec.info.abi_version == v6::VERSION {
            let entry = vm.spec.test.as_ref().map_or(entry, |t| t.pc);
            return self.run_v6_step(vm, entry, frame);
        }
        let mut call = Call::new(vm);
        {
            let mut st = self.st();
            let native = st.strands.get_mut(&id).unwrap().native.as_mut().unwrap();
            if let Some(heap) = native.temporary.take() {
                call.temp = heap
            }
            call.journal = std::mem::take(&mut native.pending);
        }
        match call.invoke(entry, Args::Step(frame)) {
            Ok(rc @ (PENDING | YIELD)) => {
                let mut st = self.st();
                let native = st.strands.get_mut(&id).unwrap().native.as_mut().unwrap();
                native.temporary = Some(call.temp);
                native.pending = call.journal;
                (rc, None)
            }
            Ok(DONE) => match call.finish() {
                Ok(effects) if !effects.has_deferred() => {
                    if !effects.is_empty() {
                        self.st()
                            .strands
                            .get_mut(&id)
                            .unwrap()
                            .acc
                            .push(Inverse::Host {
                                scope: None,
                                effects,
                            })
                    }
                    (DONE, None)
                }
                _ => {
                    self.fail_host(id, "a `trial`, `fire` or `reweave` was not finished when weaving ended".into());
                    (ERR_FAULT, Some(id))
                }
            },
            Err(msg) if call.cancelled => {
                call.vm.log(msg);
                (ERR_UNAVAILABLE, None)
            }
            _ => (ERR_FAULT, Some(id)),
        }
    }
}
