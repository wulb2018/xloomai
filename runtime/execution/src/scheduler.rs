//! 有界工作池。只在 Future 就绪时派发；空闲工作线程同时负责到期的计时器。
//! 一直在计算的任务会占住工作线程，这时另开一个顶替，见 [`busy`]。
use std::{
    cell::Cell,
    collections::{BTreeMap, VecDeque},
    future::{poll_fn, Future},
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    task::{Context, Poll, Wake, Waker},
    thread,
    time::{Duration, Instant},
};
mod clock;
pub use clock::{Alarm, Clock};
type Work = Pin<Box<dyn Future<Output = ()> + Send>>;
#[derive(Default)]
struct Ready {
    tasks: VecDeque<Arc<Task>>,
    timers: BTreeMap<(Instant, u64), Waker>,
}
#[derive(Default)]
struct Pool {
    ready: Mutex<Ready>,
    changed: Condvar,
}
fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let count = thread::available_parallelism().map_or(1, usize::from);
        for n in 0..count {
            work(n.to_string()).expect("cannot start an X worker thread");
        }
        Pool::default()
    })
}
fn work(name: String) -> std::io::Result<()> {
    let work = || {
        WORKER.set(true);
        // 有人顶替了，做完手上的就退出，线程数回到原来的。
        while !LENT.get() {
            BUSY.set(0);
            pool().tick(None);
        }
        SPARE.fetch_add(1, Ordering::Relaxed);
    };
    let thread = thread::Builder::new().name(format!("x-worker-{name}"));
    thread.spawn(work).map(drop)
}

thread_local! {
    static WORKER: Cell<bool> = const { Cell::new(false) };
    /// 手上的任务报过几次 [`busy`]。
    static BUSY: Cell<u32> = const { Cell::new(0) };
    /// 已经有别的线程顶替它。
    static LENT: Cell<bool> = const { Cell::new(false) };
}
/// 还可以顶替多少个。
static SPARE: AtomicUsize = AtomicUsize::new(256);

/// 正在做的任务还在计算，隔一小会儿报一次。报了几次还没停下，而且占着工作线程，
/// 就另开一个线程顶替，免得别的任务和计时器都轮不到。
pub fn busy() {
    BUSY.set(BUSY.get() + 1);
    if BUSY.get() == 5 {
        lend()
    }
}
// Rust 1.100 把 fetch_update 改名为 try_update，1.95 还没有新名字。
#[allow(deprecated)]
fn lend() {
    let take = |n: usize| n.checked_sub(1);
    if !WORKER.get()
        || LENT.get()
        || SPARE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, take)
            .is_err()
    {
        return;
    }
    match work("spare".into()) {
        Ok(()) => LENT.set(true),
        Err(_) => drop(SPARE.fetch_add(1, Ordering::Relaxed)),
    }
}
struct Task {
    local: Option<std::sync::Weak<clock::Local>>,
    future: Mutex<Option<Work>>,
    queued: AtomicBool,
    notified: AtomicBool,
    /// 第一次停下或者做完时打开，见 [`begin`]。
    paused: Option<Arc<Gate>>,
}
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}
impl Gate {
    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
    fn wait(&self, limit: Duration) {
        let open = self.open.lock().unwrap();
        drop(self.changed.wait_timeout_while(open, limit, |open| !*open));
    }
}
impl Wake for Task {
    fn wake(self: Arc<Self>) {
        self.notified.store(true, Ordering::SeqCst);
        if !self.queued.swap(true, Ordering::SeqCst) {
            if let Some(local) = &self.local {
                if let Some(q) = local.upgrade() {
                    q.enqueue(self)
                }
                return;
            }
            pool().ready.lock().unwrap().tasks.push_back(self);
            pool().changed.notify_one();
        }
    }
}
impl Task {
    fn run(self: Arc<Self>) {
        let task = self;
        task.notified.store(false, Ordering::SeqCst);
        let mut slot = task.future.lock().unwrap();
        if let Some(future) = slot.as_mut() {
            let w = Waker::from(task.clone());
            if future
                .as_mut()
                .poll(&mut Context::from_waker(&w))
                .is_ready()
            {
                *slot = None
            }
        }
        drop(slot);
        if let Some(gate) = &task.paused {
            gate.open()
        }
        task.queued.store(false, Ordering::SeqCst);
        if task.notified.load(Ordering::SeqCst) {
            task.wake()
        }
    }
}
impl Pool {
    fn tick(&self, until: Option<&AtomicBool>) {
        let mut q = self.ready.lock().unwrap();
        loop {
            if until.is_some_and(|r| r.load(Ordering::Acquire)) {
                return;
            }
            let delay = q
                .timers
                .first_key_value()
                .map(|((at, _), _)| at.saturating_duration_since(Instant::now()));
            if delay == Some(Duration::ZERO) {
                let (_, w) = q.timers.pop_first().unwrap();
                drop(q);
                w.wake();
                return;
            }
            if let Some(task) = q.tasks.pop_front() {
                drop(q);
                task.run();
                return;
            }
            q = if let Some(t) = delay {
                self.changed.wait_timeout(q, t).unwrap().0
            } else {
                self.changed.wait(q).unwrap()
            };
        }
    }
}
struct ResultSlot<T> {
    value: Option<T>,
    waker: Option<Waker>,
}
pub struct Job<T>(Arc<Mutex<ResultSlot<T>>>);
impl<T> Future for Job<T> {
    type Output = T;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut s = self.0.lock().unwrap();
        if let Some(v) = s.value.take() {
            Poll::Ready(v)
        } else {
            s.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}
pub fn spawn<T: Send + 'static>(body: impl Future<Output = T> + Send + 'static) -> Job<T> {
    schedule(body, When::Later(None), None)
}
/// 编排入口先走到第一个真正的等待，避免无等待的织入被误报为挂起。
pub fn start<T: Send + 'static>(body: impl Future<Output = T> + Send + 'static) -> Job<T> {
    schedule(body, When::Now, None)
}
/// 同 [`start`]，但是在工作线程上做，等它走到第一个真正的等待，最多等 `patience`。
/// 一直在计算的到时候就不等了，和停在等待上一样。
pub fn begin<T: Send + 'static>(
    body: impl Future<Output = T> + Send + 'static,
    patience: Duration,
) -> Job<T> {
    // 自己占着的那个要有人顶替，不然可能没有线程来做。
    lend();
    let gate = Arc::new(Gate::default());
    let job = schedule(body, When::Later(Some(gate.clone())), None);
    gate.wait(patience);
    job
}

/// 第一段在哪里做。
enum When {
    /// 就在这个线程上。
    Now,
    /// 工作线程上，停下时打开。
    Later(Option<Arc<Gate>>),
}
fn schedule<T: Send + 'static>(
    body: impl Future<Output = T> + Send + 'static,
    when: When,
    local: Option<std::sync::Weak<clock::Local>>,
) -> Job<T> {
    let state = Arc::new(Mutex::new(ResultSlot {
        value: None,
        waker: None,
    }));
    let result = state.clone();
    let run = async move {
        let value = body.await;
        let wake = {
            let mut s = result.lock().unwrap();
            s.value = Some(value);
            s.waker.take()
        };
        if let Some(w) = wake {
            w.wake()
        }
    };
    let immediate = matches!(when, When::Now);
    let task = Arc::new(Task {
        local,
        paused: match when {
            When::Now => None,
            When::Later(gate) => gate,
        },
        future: Mutex::new(Some(Box::pin(run))),
        queued: AtomicBool::new(immediate),
        notified: AtomicBool::new(false),
    });
    if immediate {
        task.run()
    } else {
        task.wake()
    }
    Job(state)
}

// 同步宿主入口等待结果。兼容的同步撤销回调在工作线程上嵌套时仍推进就绪队列。
struct Parker {
    thread: thread::Thread,
    worker: bool,
    ready: AtomicBool,
}
impl Wake for Parker {
    fn wake(self: Arc<Self>) {
        self.ready.store(true, Ordering::Release);
        if self.worker {
            let _lock = pool().ready.lock().unwrap();
            pool().changed.notify_all();
        } else {
            self.thread.unpark()
        }
    }
}
/// 当前线程是否属于工作池。
pub fn on_worker() -> bool {
    WORKER.get()
}
pub fn block_on<T>(f: impl Future<Output = T>) -> T {
    let signal = Arc::new(Parker {
        thread: thread::current(),
        worker: WORKER.get(),
        ready: AtomicBool::new(false),
    });
    let waker = Waker::from(signal.clone());
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(value) = f.as_mut().poll(&mut Context::from_waker(&waker)) {
            return value;
        }
        while !signal.ready.swap(false, Ordering::AcqRel) {
            if signal.worker {
                pool().tick(Some(&signal.ready))
            } else {
                thread::park()
            }
        }
    }
}

static SEQ: AtomicU64 = AtomicU64::new(1);
/// 丢弃句柄即撤销尚未触发的通知。到期回调须能在工作线程上快速完成。
#[must_use]
pub struct Timer((Instant, u64));
pub fn notify_at(at: Instant, waker: Waker) -> Timer {
    let key = Timer((at, SEQ.fetch_add(1, Ordering::Relaxed)));
    pool().ready.lock().unwrap().timers.insert(key.0, waker);
    pool().changed.notify_one();
    key
}
impl Drop for Timer {
    fn drop(&mut self) {
        pool().ready.lock().unwrap().timers.remove(&self.0);
    }
}
pub async fn sleep(delay: Duration) {
    if delay.is_zero() {
        return;
    }
    let key = Timer((Instant::now() + delay, SEQ.fetch_add(1, Ordering::Relaxed)));
    poll_fn(|cx| {
        let mut q = pool().ready.lock().unwrap();
        if Instant::now() >= key.0 .0 {
            return Poll::Ready(());
        }
        q.timers.insert(key.0, cx.waker().clone());
        pool().changed.notify_one();
        Poll::Pending
    })
    .await
}
pub async fn yield_now() {
    let mut once = false;
    poll_fn(|cx| {
        if once {
            Poll::Ready(())
        } else {
            once = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    })
    .await
}
