use crate::Branch;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex, Weak,
};
use std::task::Waker;
use std::task::{Context, Poll};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueError {
    Unavailable,
    Cancelled,
    Poisoned,
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Loading,
    Open,
    Poisoned,
    Closed,
}

#[derive(Default)]
struct State {
    phase: Phase,
    issued: u64,
    serving: u64,
    running: bool,
    // 仅统计在 changed 上睡眠的线程。异步 ticket 和激活另有各自的 Waker。
    sleepers: usize,
    next_id: u64,
    cleanup: Vec<Waker>,
    active: BTreeMap<u64, Option<Waker>>,
    waiting: BTreeMap<u64, Waker>,
    abandoned: BTreeSet<u64>,
    on_idle: Option<Waker>,
    on_free: Option<Waker>,
    providers: Vec<Weak<CallQueue>>,
}

impl State {
    fn busy(&self) -> bool {
        self.running
            || !self.active.is_empty()
            || (self.phase == Phase::Open && self.issued != self.serving)
    }

    /// 没有调用持有或排队等执行权。挂起的激活不算。
    fn free(&self) -> bool {
        !self.running && self.issued == self.serving
    }

    fn skip_cancelled(&mut self) {
        while self.abandoned.remove(&self.serving) {
            self.serving = self.serving.wrapping_add(1);
        }
    }
}

/// 每次激活使用独立队列。旧队列关闭后不可重开，旧调用不会进入下一代。
#[derive(Default)]
pub struct CallQueue {
    state: Mutex<State>,
    changed: Condvar,
    closed: AtomicBool,
}

/// 覆盖整个调用，包括调用内部的等待。执行用户代码时不持有队列锁。
#[must_use]
pub struct Turn<'a>(&'a CallQueue);

/// 分步执行的调用可以跨越多次编排。释放时归还同一代的执行权。
#[must_use]
pub struct OwnedTurn(Arc<CallQueue>);

impl CallQueue {
    pub fn publish(&self) {
        let mut s = self.state.lock().unwrap();
        if s.phase == Phase::Loading {
            s.phase = Phase::Open;
        }
    }

    /// 交出过几次执行权。没有变就说明这段时间没有代码改过线的字段。
    pub fn turns(&self) -> u64 {
        self.state.lock().unwrap().serving
    }

    pub fn is_open(&self) -> bool {
        self.state.lock().unwrap().phase == Phase::Open
    }

    pub fn is_busy(&self) -> bool {
        self.state.lock().unwrap().busy()
    }

    /// 编排线程在同一把锁下检查并登记一次性唤醒，避免刚好错过最后一次归还。
    pub fn busy_or_notify(&self, waker: &Waker) -> bool {
        let mut s = self.state.lock().unwrap();
        if !s.busy() {
            return false;
        }
        s.on_idle = Some(waker.clone());
        true
    }

    pub fn enter(&self) -> Result<Turn<'_>, QueueError> {
        self.acquire(None, None)?;
        Ok(Turn(self))
    }

    pub fn enter_owned(self: &Arc<Self>) -> Result<OwnedTurn, QueueError> {
        self.acquire(None, None)?;
        Ok(OwnedTurn(self.clone()))
    }

    /// 静止点动作不排队。若有其他调用抢先到达，留到下次推进。
    pub fn enter_if_idle(&self) -> Option<Turn<'_>> {
        let mut s = self.state.lock().unwrap();
        if s.phase != Phase::Open || s.busy() {
            return None;
        }
        s.issued = s.issued.wrapping_add(1);
        s.running = true;
        Some(Turn(self))
    }

    /// 换线前执行本线的静止点动作。挂起的激活可能一直不结束，所以只要求执行权空闲。
    /// 取不到时登记一次性唤醒，不排队，免得没人推进编排时挡住后面的调用。
    pub fn enter_if_free(&self, waker: &Waker) -> Option<Turn<'_>> {
        let mut s = self.state.lock().unwrap();
        if s.phase != Phase::Open {
            return None;
        }
        if !s.free() {
            s.on_free = Some(waker.clone());
            return None;
        }
        s.issued = s.issued.wrapping_add(1);
        s.running = true;
        Some(Turn(self))
    }

    /// 等待提供方时可以立即响应分支取消。取得执行权后由调用体在等待点检查取消。
    pub fn enter_in(self: &Arc<Self>, branch: &Branch) -> Result<Turn<'_>, QueueError> {
        branch.watch(self);
        self.acquire(Some(branch), None)?;
        Ok(Turn(self))
    }

    /// 跨线等待同时受调用方生命周期和所在分支约束。调用方退役时，
    /// 如果还没轮到这次调用，必须能在提供方继续挂起时撤掉排号。
    pub fn enter_from(
        self: &Arc<Self>,
        caller: &CallQueue,
        branch: Option<&Branch>,
    ) -> Result<Turn<'_>, QueueError> {
        if std::ptr::eq(self.as_ref(), caller) {
            return Err(QueueError::Unavailable);
        }
        {
            let mut s = caller.state.lock().unwrap();
            if caller.closed.load(Ordering::Acquire) {
                return Err(QueueError::Cancelled);
            }
            let provider = Arc::downgrade(self);
            s.providers.retain(|p| p.strong_count() != 0);
            if !s.providers.iter().any(|p| p.ptr_eq(&provider)) {
                s.providers.push(provider);
            }
        }
        if let Some(b) = branch {
            b.watch(self);
        }
        self.acquire(branch, Some(caller))?;
        Ok(Turn(self))
    }

    pub(crate) fn wake_cancelled(&self) {
        // 与 wait 共享锁，避免检查取消信号后、进入等待前漏掉唤醒。
        let _guard = self.state.lock().unwrap();
        self.changed.notify_all();
    }

    fn acquire(
        &self,
        branch: Option<&Branch>,
        caller: Option<&CallQueue>,
    ) -> Result<(), QueueError> {
        let mut s = self.state.lock().unwrap();
        // 尚未发布时不可取号，否则第一个正常请求会永远等一个空号。
        if s.phase == Phase::Loading {
            return Err(QueueError::Unavailable);
        }
        let ticket = s.issued;
        s.issued = ticket.wrapping_add(1);
        loop {
            match s.phase {
                Phase::Loading | Phase::Closed => return Err(QueueError::Unavailable),
                Phase::Poisoned => return Err(QueueError::Poisoned),
                Phase::Open
                    if branch.is_some_and(Branch::cancelled)
                        || caller.is_some_and(|c| c.closed.load(Ordering::Acquire)) =>
                {
                    s.abandoned.insert(ticket);
                    s.skip_cancelled();
                    self.notify_waiters(s);
                    return Err(QueueError::Cancelled);
                }
                Phase::Open if ticket == s.serving => {
                    s.running = true;
                    return Ok(());
                }
                Phase::Open => s = self.sleep(s),
            }
        }
    }

    /// 先拒绝所有排队及后续请求，再由拆出方在编排状态锁外等待当前调用。
    pub fn close(&self) {
        let mut s = self.state.lock().unwrap();
        self.closed.store(true, Ordering::Release);
        s.phase = Phase::Closed;
        let providers = std::mem::take(&mut s.providers);
        self.notify_waiters(s);
        // 不同时持有两根线的队列锁。
        for queue in providers.into_iter().filter_map(|p| p.upgrade()) {
            queue.wake_cancelled();
        }
    }

    /// 只供仍持有提供方代际的逆操作使用。已关闭的队列只允许独占空闲时段，
    /// 不重新发布，不接纳普通调用，也不等待挂起的 during。
    pub fn enter_cleanup(&self) -> Result<Turn<'_>, QueueError> {
        let mut s = self.state.lock().unwrap();
        if s.phase == Phase::Closed && !s.running {
            s.running = true;
            return Ok(Turn(self));
        }
        drop(s);
        self.enter()
    }

    // 在判断条件的同一把锁下登记，直到重新取得锁才注销，避免漏掉关闭或取消。
    fn sleep<'a>(
        &self,
        mut s: std::sync::MutexGuard<'a, State>,
    ) -> std::sync::MutexGuard<'a, State> {
        s.sleepers += 1;
        let mut s = self.changed.wait(s).unwrap();
        s.sleepers -= 1;
        s
    }

    pub fn wait_idle(&self) {
        let mut s = self.state.lock().unwrap();
        while s.running || !s.active.is_empty() {
            s = self.sleep(s);
        }
    }
}

impl Turn<'_> {
    pub fn poison(&self) {
        let mut s = self.0.state.lock().unwrap();
        if s.phase == Phase::Open {
            s.phase = Phase::Poisoned;
            self.0.notify_waiters(s);
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

impl Drop for OwnedTurn {
    fn drop(&mut self) {
        self.0.release();
    }
}

impl CallQueue {
    fn release(&self) {
        let mut s = self.state.lock().unwrap();
        s.running = false;
        s.serving = s.serving.wrapping_add(1);
        s.skip_cancelled();
        self.notify_waiters(s);
    }

    fn notify_waiters(&self, mut s: std::sync::MutexGuard<'_, State>) {
        let mut ready = Vec::new();
        if s.phase != Phase::Open {
            ready.extend(std::mem::take(&mut s.waiting).into_values());
            if !s.running {
                ready.append(&mut s.cleanup)
            }
            ready.extend(s.active.values_mut().filter_map(Option::take));
        } else if !s.running {
            let ticket = s.serving;
            if let Some(w) = s.waiting.remove(&ticket) {
                ready.push(w)
            }
        }
        let notify = if s.busy() { None } else { s.on_idle.take() };
        let free = if s.free() { s.on_free.take() } else { None };
        let wake_threads = s.sleepers != 0;
        drop(s);
        if wake_threads {
            self.changed.notify_all();
        }
        for w in ready {
            w.wake()
        }
        for waker in [notify, free].into_iter().flatten() {
            waker.wake();
        }
    }
}
/// 生命周期登记独立于执行权。即使挂起或无状态，拆出也必须等待登记撤销。
pub struct Activation {
    queue: Arc<CallQueue>,
    id: u64,
}
impl Activation {
    pub fn queue(&self) -> &Arc<CallQueue> {
        &self.queue
    }
    pub fn closing(&self, w: &Waker) -> bool {
        let mut s = self.queue.state.lock().unwrap();
        if s.phase != Phase::Open {
            return true;
        }
        s.active.insert(self.id, Some(w.clone()));
        false
    }
}
impl Drop for Activation {
    fn drop(&mut self) {
        let mut s = self.queue.state.lock().unwrap();
        s.active.remove(&self.id);
        self.queue.notify_waiters(s)
    }
}
impl CallQueue {
    pub fn activate(self: &Arc<Self>) -> Result<Activation, QueueError> {
        let mut s = self.state.lock().unwrap();
        if s.phase != Phase::Open {
            return Err(QueueError::Unavailable);
        }
        let id = s.next_id;
        s.next_id += 1;
        s.active.insert(id, None);
        Ok(Activation {
            queue: self.clone(),
            id,
        })
    }
    /// 已登记激活在挂起时被拆出。等执行中的调用离开，再独占执行其撤销。
    /// 不允许新调用以此入口绕过关闭。
    pub async fn resume(self: &Arc<Self>) -> Result<OwnedTurn, QueueError> {
        match self.ticket().await {
            Ok(turn) => Ok(turn),
            Err(e) => {
                std::future::poll_fn(|cx| {
                    let mut s = self.state.lock().unwrap();
                    if !matches!(s.phase, Phase::Closed | Phase::Poisoned) || s.active.is_empty() {
                        return Poll::Ready(Err(e));
                    }
                    if !s.running {
                        s.running = true;
                        return Poll::Ready(Ok(OwnedTurn(self.clone())));
                    }
                    if !s.cleanup.iter().any(|w| w.will_wake(cx.waker())) {
                        s.cleanup.push(cx.waker().clone())
                    }
                    Poll::Pending
                })
                .await
            }
        }
    }
    pub fn ticket(self: &Arc<Self>) -> Ticket {
        Ticket {
            queue: self.clone(),
            number: None,
        }
    }
}
pub struct Ticket {
    queue: Arc<CallQueue>,
    number: Option<u64>,
}
impl Future for Ticket {
    type Output = Result<OwnedTurn, QueueError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let mut s = this.queue.state.lock().unwrap();
        if s.phase != Phase::Open {
            return Poll::Ready(Err(QueueError::Unavailable));
        }
        let n = *this.number.get_or_insert_with(|| {
            let next = s.issued;
            s.issued = s.issued.wrapping_add(1);
            next
        });
        if n == s.serving && !s.running {
            s.waiting.remove(&n);
            this.number = None;
            s.running = true;
            Poll::Ready(Ok(OwnedTurn(this.queue.clone())))
        } else {
            s.waiting.insert(n, cx.waker().clone());
            Poll::Pending
        }
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(n) = self.number {
            let mut s = self.queue.state.lock().unwrap();
            s.waiting.remove(&n);
            if s.phase == Phase::Open {
                s.abandoned.insert(n);
                s.skip_cancelled();
                self.queue.notify_waiters(s);
            }
        }
    }
}
