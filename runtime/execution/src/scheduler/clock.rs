//! 每个虚拟时钟有自己的就绪队列。单线程宿主在静止点驱动，绝不拨动其他实例的时间。
use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    Weak,
};

pub(super) struct Local {
    origin: Instant,
    state: Mutex<State>,
    /// 有操作因为要碰真的外界被拒绝过。
    offline: AtomicBool,
}
struct State {
    now: Instant,
    ready: Ready,
    seq: u64,
}
impl Local {
    pub(super) fn enqueue(&self, task: Arc<Task>) {
        self.state.lock().unwrap().ready.tasks.push_back(task)
    }
    // 一轮先推进一个就绪任务。没有可运行任务才跳时，同一时刻的通知一起取出。
    fn tick(&self, advance: bool) -> bool {
        let mut s = self.state.lock().unwrap();
        if let Some(task) = s.ready.tasks.pop_front() {
            drop(s);
            task.run();
            return true;
        }
        let Some((&(first, _), _)) = s.ready.timers.first_key_value() else {
            return false;
        };
        if !advance && first > s.now {
            return false;
        }
        s.now = s.now.max(first);
        let mut wakes = vec![];
        while s
            .ready
            .timers
            .first_key_value()
            .is_some_and(|(&(at, _), _)| at <= s.now)
        {
            wakes.push(s.ready.timers.pop_first().unwrap().1);
        }
        drop(s);
        for w in wakes {
            w.wake()
        }
        true
    }
}

#[derive(Clone, Default)]
pub struct Clock(Option<Arc<Local>>);

#[must_use]
pub struct Alarm {
    at: Instant,
    real: Option<Timer>,
    local: Option<(Weak<Local>, u64)>,
}
impl Alarm {
    pub fn is_pending(&self) -> bool {
        if let Some(timer) = &self.real {
            return pool().ready.lock().unwrap().timers.contains_key(&timer.0);
        }
        self.local.as_ref().is_some_and(|(q, seq)| {
            q.upgrade().is_some_and(|q| {
                q.state
                    .lock()
                    .unwrap()
                    .ready
                    .timers
                    .contains_key(&(self.at, *seq))
            })
        })
    }
}
impl Drop for Alarm {
    fn drop(&mut self) {
        if let Some((q, seq)) = self.local.take() {
            if let Some(q) = q.upgrade() {
                let old = q.state.lock().unwrap().ready.timers.remove(&(self.at, seq));
                drop(old);
            }
        }
    }
}

impl Clock {
    pub fn virtual_time() -> Self {
        let origin = Instant::now();
        Self(Some(Arc::new(Local {
            origin,
            state: Mutex::new(State {
                now: origin,
                ready: Ready::default(),
                seq: 0,
            }),
            offline: Default::default(),
        })))
    }
    pub fn is_virtual(&self) -> bool {
        self.0.is_some()
    }
    /// 记下测试想碰真的外界，返回拒绝的原因。
    pub fn offline(&self, why: impl std::fmt::Display) -> String {
        if let Some(local) = &self.0 {
            local.offline.store(true, Relaxed);
        }
        format!("offline: {why}")
    }
    /// 有没有因为 [`Clock::offline`] 拒绝过。
    pub fn went_offline(&self) -> bool {
        self.0.as_ref().is_some_and(|l| l.offline.load(Relaxed))
    }
    pub fn instant(&self) -> Instant {
        self.0
            .as_ref()
            .map_or_else(Instant::now, |q| q.state.lock().unwrap().now)
    }
    pub fn elapsed_virtual(&self) -> Option<Duration> {
        self.0
            .as_ref()
            .map(|q| self.instant().duration_since(q.origin))
    }
    pub fn notify_at(&self, at: Instant, waker: Waker) -> Alarm {
        let Some(q) = &self.0 else {
            return Alarm {
                at,
                real: Some(super::notify_at(at, waker)),
                local: None,
            };
        };
        let mut s = q.state.lock().unwrap();
        let seq = s.seq;
        s.seq += 1;
        s.ready.timers.insert((at, seq), waker);
        Alarm {
            at,
            real: None,
            local: Some((Arc::downgrade(q), seq)),
        }
    }
    pub async fn sleep(&self, delay: Duration) {
        if !self.is_virtual() {
            return super::sleep(delay).await;
        }
        let end = self.instant() + delay;
        let mut alarm = None;
        poll_fn(|cx| {
            if self.instant() >= end {
                return Poll::Ready(());
            }
            alarm = Some(self.notify_at(end, cx.waker().clone()));
            Poll::Pending
        })
        .await
    }
    pub fn spawn<T: Send + 'static>(
        &self,
        body: impl Future<Output = T> + Send + 'static,
    ) -> Job<T> {
        schedule(body, When::Later(None), self.0.as_ref().map(Arc::downgrade))
    }
    pub fn start<T: Send + 'static>(
        &self,
        body: impl Future<Output = T> + Send + 'static,
    ) -> Job<T> {
        schedule(body, When::Now, self.0.as_ref().map(Arc::downgrade))
    }
    /// 见 [`super::begin`]。虚拟时钟下同 [`Clock::start`]。
    pub fn begin<T: Send + 'static>(
        &self,
        body: impl Future<Output = T> + Send + 'static,
        patience: Duration,
    ) -> Job<T> {
        match self.is_virtual() {
            true => self.start(body),
            false => super::begin(body, patience),
        }
    }
    pub fn tick(&self) -> bool {
        self.0.as_ref().is_some_and(|q| q.tick(true))
    }
    /// 只推进当前时刻可运行的任务和已经到期的通知。
    pub fn tick_ready(&self) -> bool {
        self.0.as_ref().is_some_and(|q| q.tick(false))
    }
    /// 队列静止后，区分等定时器和没有任何唤醒来源。
    pub fn has_timer(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|q| !q.state.lock().unwrap().ready.timers.is_empty())
    }
    pub fn block_on<T>(&self, f: impl Future<Output = T>) -> T {
        if !self.is_virtual() {
            return super::block_on(f);
        }
        let mut f = std::pin::pin!(f);
        let signal = Arc::new(Parker {
            thread: thread::current(),
            worker: false,
            ready: AtomicBool::new(false),
        });
        let w = Waker::from(signal.clone());
        loop {
            signal.ready.store(false, Ordering::Release);
            if let Poll::Ready(v) = f.as_mut().poll(&mut Context::from_waker(&w)) {
                return v;
            }
            while !signal.ready.load(Ordering::Acquire) {
                if !self.tick() {
                    thread::park()
                }
            }
        }
    }
}
