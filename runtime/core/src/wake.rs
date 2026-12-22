//! 唤醒：分步激活里 `PENDING` 的另一半。
//!
//! 每次激活（论文的一个 episode）分到一个令牌：高 32 位是运行时编号，低 32 位是该运行时内的序号。
//! `wake(token)` 是一个不需要上下文的宿主函数，任何线程、任何时候都能调用——
//! 线可以把它和令牌交给事件源（定时器、I/O 完成、另一根线的工具），事件发生时调用。
//! 令牌所属的激活已经结束（被 L-Divert 拆掉、失败、或运行时已销毁）时，唤醒被忽略。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, Thread};
use std::time::Duration;

#[derive(Default)]
struct Queue {
    tokens: Vec<u64>,
    /// 每次通知加一。别的线程可能先取走令牌，所以等待的一方看它有没有变。
    epoch: u64,
    /// 在等调用结果、可以顺便推进编排的线程。
    helpers: Vec<Thread>,
}

#[derive(Default)]
pub struct Wakeups {
    queue: Mutex<Queue>,
    cv: Condvar,
}

/// 登记期间，来了通知就叫醒这个线程。
pub(crate) struct Helper<'a>(&'a Wakeups);
impl Drop for Helper<'_> {
    fn drop(&mut self) {
        let me = thread::current().id();
        let mut q = self.0.queue.lock().unwrap();
        q.helpers.retain(|t| t.id() != me);
        // 通知可能只叫醒了自己，走之前转给下一个。
        if !q.tokens.is_empty() {
            q.call_helper()
        }
    }
}
impl Queue {
    fn call_helper(&self) {
        if let Some(t) = self.helpers.first() {
            t.unpark()
        }
    }
}

impl std::task::Wake for Wakeups {
    fn wake(self: Arc<Self>) {
        self.notify();
    }
}

impl Wakeups {
    fn push(&self, token: u64) {
        let mut q = self.queue.lock().unwrap();
        q.tokens.push(token);
        q.epoch += 1;
        q.call_helper();
        self.cv.notify_all();
    }

    /// 编排线程也可能在等宿主条件块或调用结束。0 保留给不带激活令牌的通知。
    pub(crate) fn notify(&self) {
        let mut q = self.queue.lock().unwrap();
        if q.tokens.is_empty() {
            q.tokens.push(0);
        }
        q.epoch += 1;
        q.call_helper();
        self.cv.notify_all();
    }

    pub(crate) fn help(&self) -> Helper<'_> {
        self.queue.lock().unwrap().helpers.push(thread::current());
        Helper(self)
    }

    /// 是否有还没处理的通知。
    pub(crate) fn pending(&self) -> bool {
        !self.queue.lock().unwrap().tokens.is_empty()
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.queue.lock().unwrap().epoch
    }

    /// 取走积压的唤醒令牌。
    pub fn drain(&self) -> Vec<u64> {
        std::mem::take(&mut self.queue.lock().unwrap().tokens)
    }

    /// 等到 `seen` 之后有新的通知，或者超时。
    pub(crate) fn wait(&self, seen: u64, timeout: Duration) {
        let q = self.queue.lock().unwrap();
        drop(
            self.cv
                .wait_timeout_while(q, timeout, |q| q.epoch == seen)
                .unwrap(),
        );
    }
}

static REGISTRY: Mutex<Vec<(u32, Weak<Wakeups>)>> = Mutex::new(Vec::new());
static NEXT_RUNTIME: AtomicU32 = AtomicU32::new(1);

/// 登记一个运行时的唤醒队列，返回运行时编号。
pub fn register(w: &Arc<Wakeups>) -> u32 {
    let id = NEXT_RUNTIME.fetch_add(1, Ordering::Relaxed);
    let mut reg = REGISTRY.lock().unwrap();
    reg.retain(|(_, w)| w.strong_count() > 0);
    reg.push((id, Arc::downgrade(w)));
    id
}

pub fn unregister(id: u32) {
    REGISTRY.lock().unwrap().retain(|(r, _)| *r != id);
}

pub fn token(runtime: u32, seq: u32) -> u64 {
    ((runtime as u64) << 32) | seq as u64
}

/// 交给线的唤醒函数（`HostApi::wake`）。
pub extern "win64" fn wake(token: u64) {
    // 和其他宿主回调一样先检查剩余栈：线递归到快溢出时调用 wake，宁可丢掉这次唤醒也不让宿主代码溢出。
    let Some(_scope) = crate::guard::enter_host() else {
        return;
    };
    let rt = (token >> 32) as u32;
    let target = REGISTRY
        .lock()
        .unwrap()
        .iter()
        .find(|(r, _)| *r == rt)
        .and_then(|(_, w)| w.upgrade());
    if let Some(w) = target {
        w.push(token);
    }
}
