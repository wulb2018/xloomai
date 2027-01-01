//! v6 无栈激活。线内代码只登记等待；退出故障保护边界以后才调度子任务。
use super::*;
use std::{
    future::{poll_fn, Future},
    pin::Pin,
    sync::Weak,
    task::{Poll, Wake},
};
use x_execution::{Activation, OwnedTurn};
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Default)]
struct Signal {
    stopped: AtomicBool,
    wake: Mutex<Option<Waker>>,
    children: Mutex<Vec<Weak<Signal>>>,
    parent: Option<Stop>,
    /// 激活由 HTTP 请求或远程调用发起。
    routed: bool,
    /// 这段代码所在的激活。
    queue: Mutex<Weak<CallQueue>>,
    /// 执行这段代码的线。
    strand: Option<StrandId>,
    /// 这段代码正在进行的遍历。
    walks: Mutex<Vec<walks::Entry>>,
}
#[derive(Clone, Default)]
pub(super) struct Stop(Arc<Signal>);
impl Stop {
    pub(super) fn stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Acquire)
    }
    /// 阻塞的操作占着线程，取消信号要等它返回才能送到，所以由它自己沿调用链查。
    pub(super) fn closing(&self) -> bool {
        self.stopped()
            || self
                .0
                .queue
                .lock()
                .unwrap()
                .upgrade()
                .is_some_and(|q| !q.is_open())
            || self.0.parent.as_ref().is_some_and(Stop::closing)
    }
    pub(super) fn for_request() -> Self {
        Self(Arc::new(Signal {
            routed: true,
            ..Default::default()
        }))
    }
    pub(super) fn routed(&self) -> bool {
        self.0.routed || self.0.parent.as_ref().is_some_and(Stop::routed)
    }
    /// 从哪些线里一路调用过来，包括现在这一根。
    pub(super) fn callers(&self) -> Vec<StrandId> {
        let mut found: Vec<_> = self.0.strand.into_iter().collect();
        found.extend(self.0.parent.iter().flat_map(Stop::callers));
        found
    }
    pub(super) fn walk(&self, entry: walks::Entry) {
        self.0.walks.lock().unwrap().push(entry)
    }
    pub(super) fn walked(&self) {
        self.0.walks.lock().unwrap().pop();
    }
    /// 这次调用和一路上各层调用正在进行的遍历。
    pub(super) fn walks(&self) -> Vec<u64> {
        let mut found: Vec<_> = {
            let walks = self.0.walks.lock().unwrap();
            walks.iter().map(|w| w.serial).collect()
        };
        found.extend(self.0.parent.iter().flat_map(Stop::walks));
        found
    }
    /// `who` 在线 `me` 对依赖 `port` 的某次遍历里。`pay` 和 `together` 的分支里可以用外面的。
    pub(super) fn covers(&self, me: StrandId, port: usize, who: StrandId) -> bool {
        self.0.strand.is_none_or(|s| s == me)
            && (self
                .0
                .walks
                .lock()
                .unwrap()
                .iter()
                .any(|w| w.covers(port, who))
                || (self.0.parent.as_ref()).is_some_and(|p| p.covers(me, port, who)))
    }
    /// 线自己的织入体和条件块。
    fn of(strand: StrandId) -> Self {
        Self(Arc::new(Signal {
            strand: Some(strand),
            ..Default::default()
        }))
    }
    pub(super) fn child(&self, strand: Option<StrandId>) -> Self {
        let s = Self(Arc::new(Signal {
            parent: Some(self.clone()),
            strand,
            ..Default::default()
        }));
        let mut children = self.0.children.lock().unwrap();
        children.retain(|c| c.strong_count() > 0);
        children.push(Arc::downgrade(&s.0));
        if self.stopped() {
            s.cancel()
        }
        s
    }
    pub(super) fn cancel(&self) {
        if !self.0.stopped.swap(true, Ordering::AcqRel) {
            let children = std::mem::take(&mut *self.0.children.lock().unwrap());
            for child in children.into_iter().filter_map(|c| c.upgrade()) {
                Self(child).cancel()
            }
            let w = self.0.wake.lock().unwrap().take();
            if let Some(w) = w {
                w.wake()
            }
        }
    }
    pub(super) async fn until<T>(&self, f: impl Future<Output = T>) -> Option<T> {
        let mut f = std::pin::pin!(f);
        let result = poll_fn(|cx| {
            *self.0.wake.lock().unwrap() = Some(cx.waker().clone());
            if self.stopped() {
                Poll::Ready(None)
            } else {
                f.as_mut().poll(cx).map(Some)
            }
        })
        .await;
        self.0.wake.lock().unwrap().take();
        result
    }
    // 取消只发信号。必须驱动到结束，才能释放参数、环境和帧。
    pub(super) async fn watch<T>(&self, active: &Activation, f: impl Future<Output = T>) -> T {
        *self.0.queue.lock().unwrap() = Arc::downgrade(active.queue());
        let mut f = std::pin::pin!(f);
        poll_fn(|cx| {
            if active.closing(cx.waker()) {
                self.cancel()
            }
            f.as_mut().poll(cx)
        })
        .await
    }
}

#[derive(Default)]
pub(super) struct Chain {
    queue: Option<Arc<CallQueue>>,
    turn: Option<OwnedTurn>,
}
impl Chain {
    pub(super) async fn enter(
        queue: Arc<CallQueue>,
        stateless: bool,
        stop: &Stop,
    ) -> Result<Self, String> {
        if stateless {
            return Ok(Self::default());
        }
        let turn = stop
            .until(queue.ticket())
            .await
            .ok_or("the call was cancelled")?
            .map_err(|_| "the call queue is closed")?;
        Ok(Self {
            queue: Some(queue),
            turn: Some(turn),
        })
    }
    fn release(&mut self) {
        self.turn.take();
    }
    // 立即完成的跨线调用并未真正挂起，只有 Future 尚未就绪时才放行队尾。
    async fn wait<T>(&mut self, retain: bool, f: impl Future<Output = T>) -> T {
        let mut f = std::pin::pin!(f);
        poll_fn(|cx| {
            let result = f.as_mut().poll(cx);
            if !retain && result.is_pending() {
                self.release()
            }
            result
        })
        .await
    }
    async fn resume(&mut self) -> Result<(), String> {
        if let Some(q) = &self.queue {
            if self.turn.is_none() {
                self.turn = Some(
                    q.resume()
                        .await
                        .map_err(|_| "the strand was removed before it could resume")?,
                )
            }
        }
        Ok(())
    }
}

pub(super) struct Group {
    pub count: usize,
    pub limit: usize,
    pub entry: usize,
    pub env: usize,
    pub snapshot: usize,
}
pub(super) struct Waiting {
    op: &'static str,
    args: abi::Args,
    cell: usize,
    token: [u8; 16],
    result: Option<u64>,
}
impl Call<'_> {
    pub(super) fn wait_op(&mut self, op: &'static str, args: &mut abi::Args) -> Result<(), String> {
        let index = match op {
            "tool.wait" | "serve.wait" | "draft.wait" => 5,
            "approve.wait" => 2,
            "tool_json.wait" => 4,
            "remove.wait" | "sleep.wait" | "trial_undo.wait" => 1,
            "call.wait" | "act.wait" | "pay.wait" | "replace.wait" | "plug.wait" | "weave.wait" => {
                4
            }
            "together.wait" | "field_wait.wait" | "many_call.wait" => 5,
            _ => return Err("unknown wait operation".into()),
        };
        let cell = args[index] as usize;
        if cell == 0 || !cell.is_multiple_of(8) || cell.checked_add(16).is_none() {
            return Err("invalid address or alignment of a wait slot".into());
        }
        let bytes = guard::copy_in(cell, 16).ok_or("cannot read the wait slot")?;
        if let Some(wait) = self.waiting.take() {
            if cell != wait.cell
                || op != wait.op
                || bytes != wait.token
                || args[..index] != wait.args[..index]
            {
                return Err("the wait slot or its arguments do not match on resume".into());
            }
            args[0] = wait.result.ok_or("the wait is not finished")?;
            if let Some(turn) = self.native_delivery.take() {
                if self.interrupted() || !turn.accepts(self.undo) {
                    args[0] = 1;
                }
            }
            if let Some(delivery) = self.delivery.take() {
                if self.interrupted() || !delivery.accept(&mut self.received) {
                    args[0] = 1;
                }
            }
            if let Some(receipt) = self.receipt.take() {
                // 这时已经到了时限或者取消了，程序不会用它，还回去。
                if self.interrupted() {
                    args[0] = 1
                } else {
                    self.received |= receipt.accept()
                }
            }
            copy_out(cell, &[0; 16])?;
            return Ok(());
        }
        if bytes != [0; 16] {
            return Err("the wait slot was not cleared or is no longer valid".into());
        }
        if self.interrupted() && op != "trial_undo.wait" {
            args[0] = match op {
                "together.wait" => (-2i64) as u64,
                "pay.wait" => 2,
                _ => 1,
            };
            return Ok(());
        }
        if op == "sleep.wait" && args[0] as i64 <= 0 {
            args[0] = u64::from(self.interrupted());
            return Ok(());
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut token = [0; 16];
        token[..8].copy_from_slice(&NEXT.fetch_add(1, Ordering::Relaxed).to_le_bytes());
        token[8..].copy_from_slice(&self.vm.id.to_le_bytes());
        copy_out(cell, &token)?;
        self.waiting = Some(Waiting {
            op,
            args: *args,
            cell,
            token,
            result: None,
        });
        args[0] = if op == "together.wait" {
            (-3i64) as u64
        } else {
            3
        };
        Ok(())
    }

    /// 将一个宿主入口驱动到终态。局部 step 的子帧由 XIR 调用方管理。
    pub(super) fn drive<'a>(
        &'a mut self,
        pc: usize,
        args: Args,
        chain: &'a mut Chain,
    ) -> BoxFuture<'a, Result<i32, String>> {
        Box::pin(async move {
            let (role, head) = match args {
                Args::Entry(this, a, r) => (v6::ENTRY, vec![this, a, r]),
                Args::Branch(env, i) => (v6::BRANCH, vec![env, i as usize]),
                Args::Step(env) => (v6::THUNK, vec![env]),
            };
            let Some((size, align)) = self.vm.spec.layout(pc, role)? else {
                return self.invoke(pc, args);
            };
            let frames = Heap::new(self.vm.heap.live.clone());
            let frame = frames.alloc(size, align)?;
            for (i, n) in head.into_iter().enumerate() {
                copy_out(frame + 8 * (i + 1), &n.to_le_bytes())?
            }
            self.steps(pc, frame, chain, role == v6::BRANCH).await
        })
    }
    fn steps<'a>(
        &'a mut self,
        pc: usize,
        frame: usize,
        chain: &'a mut Chain,
        branch: bool,
    ) -> BoxFuture<'a, Result<i32, String>> {
        Box::pin(async move {
            loop {
                let rc = self.invoke(pc, Args::Step(frame))?;
                match rc {
                    DONE | 3 if self.waiting.is_none() && (rc == DONE || branch) => {
                        return Ok(if rc == 3 { 1 } else { 0 })
                    }
                    YIELD if self.waiting.is_none() => {
                        if self.stop.stopped() {
                            return Err("the activation was cancelled".into());
                        }
                        scheduler::yield_now().await
                    }
                    PENDING => {
                        let wait = self
                            .waiting
                            .as_ref()
                            .filter(|w| w.result.is_none())
                            .ok_or("PENDING without a wait operation")?;
                        let (op, [x, y, z, w, s, _]) = (wait.op, wait.args);
                        let retain = self.undo
                            || self.inherited
                            || self.holds != 0
                            || !self.journal.trials.is_empty();
                        // pay 在同一激活链内推进，只有其体实际挂起时才让出。
                        let result = match op {
                            "weave.wait" | "remove.wait" | "tool.wait" | "serve.wait"
                            | "tool_json.wait" | "draft.wait" | "approve.wait" => {
                                let a = wait.args;
                                self.testing(op.trim_end_matches(".wait"), a).await?
                            }
                            "sleep.wait" => u64::from(
                                chain
                                    .wait(
                                        retain,
                                        self.stop
                                            .until(self.vm.clock.sleep(Duration::from_nanos(x))),
                                    )
                                    .await
                                    .is_none()
                                    || self.interrupted(),
                            ),
                            "field_wait.wait" => {
                                let limit = u64::try_from(w as i64).ok();
                                chain
                                    .wait(
                                        retain,
                                        self.field_wait(
                                            (x as usize, y as usize),
                                            z as usize,
                                            limit.map(Duration::from_nanos),
                                            s as usize,
                                        ),
                                    )
                                    .await?
                            }
                            "replace.wait" => {
                                let run = self.replace((x, y), z as usize, w as usize, retain);
                                chain.wait(retain, run).await?
                            }
                            "plug.wait" => {
                                let run = self.plug((x, y), z as usize, w as usize, retain);
                                chain.wait(retain, run).await?
                            }
                            "call.wait" | "act.wait" => {
                                let result = chain
                                    .wait(
                                        retain,
                                        self.cross_wait(
                                            x as usize,
                                            y as usize,
                                            z as usize,
                                            w as usize,
                                            op == "act.wait",
                                        ),
                                    )
                                    .await;
                                chain.resume().await?;
                                result?
                            }
                            "many_call.wait" => {
                                let run = self
                                    .many_call(x as usize, y as usize, z, w as usize, s as usize);
                                let result = chain.wait(retain, run).await;
                                chain.resume().await?;
                                result?
                            }
                            "pay.wait" => {
                                self.pay_wait(
                                    x as i64, y as i64, z as usize, w as usize, retain, chain,
                                )
                                .await?
                            }
                            "together.wait" => {
                                self.group_wait(
                                    Group {
                                        count: x as usize,
                                        limit: y as usize,
                                        entry: z as usize,
                                        env: w as usize,
                                        snapshot: s as usize,
                                    },
                                    chain,
                                    retain,
                                )
                                .await?
                            }
                            "trial_undo.wait" => {
                                if self.journal.trials.last().map(|t| t.0) != Some(x) {
                                    return Err("the undo points do not match".into());
                                }
                                std::mem::take(&mut self.journal.effects).unwind().await;
                                self.journal.end(x, false)?;
                                0
                            }
                            _ => unreachable!(),
                        };
                        chain.resume().await?;
                        self.waiting.as_mut().unwrap().result = Some(result);
                        self.publish_branch();
                    }
                    _ => {
                        return Err(format!(
                            "step returned {rc}, which does not match its wait state"
                        ))
                    }
                }
            }
        })
    }
    pub(super) async fn rollback(&mut self) {
        std::mem::take(&mut self.journal.effects).unwind().await;
        while let Some((_, outer)) = self.journal.trials.pop() {
            outer.unwind().await
        }
    }
    async fn pay_wait(
        &mut self,
        tokens: i64,
        nanos: i64,
        pc: usize,
        env: usize,
        retain: bool,
        chain: &mut Chain,
    ) -> Result<u64, String> {
        if tokens < -1 || nanos < -1 {
            return Err("invalid budget".into());
        }
        let timeout = u64::try_from(nanos).ok().map(Duration::from_nanos);
        let mut sub = self.child(self.vm.clone());
        let limit = Arc::new(Limit {
            stop: sub.stop.clone(),
            budget: Budget::with_clock(self.vm.clock.clone(), u64::try_from(tokens).ok(), timeout),
            exceeded: AtomicBool::new(false),
        });
        sub.inherited = retain;
        sub.lines = self.lines.clone();
        sub.readers = self.readers.clone();
        sub.loans = self.loans.clone();
        sub.limits.push(limit.clone());
        if limit.over() {
            return Ok(1);
        }
        let stop = sub.stop.clone();
        let result = {
            let mut run = sub.drive(pc, Args::Step(env), chain);
            let mut alarm = std::pin::pin!(self.vm.clock.sleep(timeout.unwrap_or_default()));
            poll_fn(|cx| {
                if timeout.is_some() && !stop.stopped() && alarm.as_mut().poll(cx).is_ready() {
                    limit.exceeded.store(true, Ordering::Release);
                    stop.cancel()
                }
                run.as_mut().poll(cx)
            })
            .await
        };
        // 收到了内容又做完了，正好这时到时限也算成功，否则这些内容就丢了。
        let kept = sub.received && !sub.cancelled && result == Ok(0);
        self.received |= kept;
        if !kept && (limit.over() || sub.cancelled || self.interrupted() || result != Ok(0)) {
            sub.rollback().await;
            if self.interrupted() {
                return Ok(2);
            }
            if limit.over() {
                return Ok(1);
            }
            if sub.cancelled {
                return Ok(2);
            }
            return Err(result
                .err()
                .unwrap_or_else(|| "invalid return value from `pay`".into()));
        }
        self.journal.effects.append(sub.finish()?);
        Ok(0)
    }
}

impl Call<'_> {
    pub(super) async fn group_wait(
        &mut self,
        Group {
            count: n,
            limit,
            entry: pc,
            env,
            snapshot: snap,
        }: Group,
        chain: &mut Chain,
        retain: bool,
    ) -> Result<u64, String> {
        if n > isize::MAX as usize || limit > isize::MAX as usize {
            return Err("invalid number of branches".into());
        }
        self.vm.spec.layout(pc, v6::BRANCH)?;
        if n == 0 {
            return Ok(u64::MAX);
        }
        let cancel = self.stop.child(None);
        let ledger = Arc::new(Mutex::new(Effects::default()));
        let error = Arc::new(Mutex::new(None));
        let next = Arc::new(AtomicUsize::new(0));
        let received = Arc::new(AtomicBool::new(false));
        let mut jobs = Vec::new();
        let width = if limit == 0 { n } else { n.min(limit) };
        jobs.try_reserve(width).map_err(|_| "too many branches")?;
        for _ in 0..width {
            let vm = self.vm.clone();
            let temp = self.temp.clone();
            let temps = self.temps.inherit();
            let limits = self.limits.clone();
            let snapshot = self.snapshot.or(Some(snap));
            let undo = self.undo;
            let stop = cancel.clone();
            let group = ledger.clone();
            let first = error.clone();
            let index = next.clone();
            let lines = self.lines.clone();
            let readers = self.readers.clone();
            let loans = self.loans.clone();
            let received = received.clone();
            jobs.push(self.vm.clock.spawn(async move {
                while !stop.stopped() {
                    let i = index.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    if stop.stopped() {
                        break;
                    }
                    let mut sub = Call::new(vm.clone());
                    sub.temp = temp.clone();
                    sub.temps = temps.clone();
                    sub.group = Some(group.clone());
                    sub.branch_root = true;
                    sub.undo = undo;
                    sub.snapshot = snapshot;
                    sub.limits = limits.clone();
                    sub.lines = lines.clone();
                    sub.readers = readers.clone();
                    sub.loans = loans.clone();
                    sub.stop = stop.child(None);
                    let result = sub
                        .drive(pc, Args::Branch(env, i as u64), &mut Chain::default())
                        .await;
                    sub.publish_branch();
                    received.fetch_or(sub.received, Ordering::AcqRel);
                    let cancelled = sub.cancelled;
                    let status = match result {
                        Ok(0) if sub.journal.trials.is_empty() => continue,
                        Ok(1) => Ok(i as u64),
                        Err(_) if cancelled => Ok((-2i64) as u64),
                        Err(msg) => Err(msg),
                        _ => Err("invalid return code or trial of a branch".to_owned()),
                    };
                    first.lock().unwrap().get_or_insert(status);
                    stop.cancel();
                    sub.rollback().await;
                    break;
                }
            }));
        }
        chain
            .wait(retain, async move {
                for job in jobs {
                    job.await
                }
            })
            .await;
        // 分支不能改字段，撤销却可能要写。先拿回父激活的执行权。
        chain.resume().await?;
        let effects = std::mem::take(&mut *ledger.lock().unwrap());
        let failure = error.lock().unwrap().take();
        // 和 `pay` 一样，都做完了又收到过内容，就不因为时限作废。
        let kept = failure.is_none() && received.load(Ordering::Acquire);
        self.received |= kept;
        if !kept && (self.interrupted() || failure.is_some()) {
            effects.unwind().await;
            return failure.unwrap_or(Ok((-2i64) as u64));
        }
        self.journal.effects.append(effects);
        Ok(u64::MAX)
    }
}

// 编排线程只轮询完成通知。取消时先收回所有引用帧的子激活。
pub(crate) struct ScopeJob {
    clock: scheduler::Clock,
    stop: Stop,
    job: Option<scheduler::Job<Result<Effects, String>>>,
}
impl ScopeJob {
    pub(super) fn new(vm: Vm, pc: usize, frame: usize, during_heap: Option<Arc<Heap>>) -> Self {
        let stop = Stop::of(vm.id);
        let child = stop.clone();
        let clock = vm.clock.clone();
        let patience = vm.st().patience(vm.id);
        let body = async move {
            let mut call = Call::new(vm);
            call.stop = child.clone();
            let queue = call.vm.st().strands[&call.vm.id].calls.clone();
            let _heap = during_heap;
            let active = if _heap.is_some() {
                Some(
                    queue
                        .activate()
                        .map_err(|_| "the queue of `during` is closed")?,
                )
            } else {
                None
            };
            let mut chain = if active.is_some() {
                Chain::enter(queue, call.vm.spec.info.stateless, &child).await?
            } else {
                Chain::default()
            };
            let run = call.steps(pc, frame, &mut chain, false);
            let status = if let Some(a) = &active {
                child.watch(a, run).await
            } else {
                run.await
            };
            if child.stopped() || status != Ok(0) {
                call.rollback().await;
                return Err(status
                    .err()
                    .unwrap_or_else(|| "the activation was cancelled".into()));
            }
            call.finish()
        };
        let job = match patience {
            Some(limit) => clock.begin(body, limit),
            None => clock.start(body),
        };
        Self {
            stop,
            clock,
            job: Some(job),
        }
    }
    pub(super) fn poll(&mut self, w: &Waker) -> Poll<Result<Effects, String>> {
        let result =
            Pin::new(self.job.as_mut().unwrap()).poll(&mut std::task::Context::from_waker(w));
        if result.is_ready() {
            self.job.take();
        }
        result
    }
}
impl Drop for ScopeJob {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            self.stop.cancel();
            drop(self.clock.block_on(job))
        }
    }
}
pub(super) struct Token(pub(super) u64);
impl Wake for Token {
    fn wake(self: Arc<Self>) {
        wake::wake(self.0)
    }
}
impl Runtime {
    pub(super) fn run_v6_step(
        &self,
        vm: Vm,
        entry: usize,
        frame: usize,
    ) -> (i32, Option<StrandId>) {
        let id = vm.id;
        let (token, task) = {
            let mut st = self.st();
            let f = st.strands.get_mut(&id).unwrap();
            (f.token, f.native.as_mut().unwrap().task.take())
        };
        let mut task = task.unwrap_or_else(|| ScopeJob::new(vm, entry, frame, None));
        match task.poll(&Waker::from(Arc::new(Token(token)))) {
            Poll::Pending => {
                self.st()
                    .strands
                    .get_mut(&id)
                    .unwrap()
                    .native
                    .as_mut()
                    .unwrap()
                    .task = Some(task);
                (PENDING, None)
            }
            Poll::Ready(Ok(effects)) if !effects.has_deferred() => {
                if !effects.is_empty() {
                    self.st()
                        .strands
                        .get_mut(&id)
                        .unwrap()
                        .acc
                        .push(Inverse::Host {
                            scope: None,
                            effects,
                        });
                }
                (DONE, None)
            }
            Poll::Ready(result) => {
                self.fail_host(
                    id,
                    result.err().unwrap_or_else(|| {
                        "`fire` and `reweave` are not allowed while weaving".into()
                    }),
                );
                (ERR_FAULT, Some(id))
            }
        }
    }
}
