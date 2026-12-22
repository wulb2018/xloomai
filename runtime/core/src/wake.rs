//! 唤醒：分步激活里 `PENDING` 的另一半。
//!
//! 每次激活（论文的一个 episode）分到一个令牌：高 32 位是运行时编号，低 32 位是该运行时内的序号。
//! `wake(token)` 是一个不需要上下文的宿主函数，任何线程、任何时候都能调用——
//! 线可以把它和令牌交给事件源（定时器、I/O 完成、另一根线的工具），事件发生时调用。
//! 令牌所属的激活已经结束（被 L-Divert 拆掉、失败、或运行时已销毁）时，唤醒被忽略。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

#[derive(Default)]
pub struct Wakeups {
    queue: Mutex<Vec<u64>>,
    cv: Condvar,
}

impl std::task::Wake for Wakeups {
    fn wake(self: Arc<Self>) {
        self.notify();
    }
}

impl Wakeups {
    fn push(&self, token: u64) {
        self.queue.lock().unwrap().push(token);
        self.cv.notify_all();
    }

    /// 编排线程也可能在等宿主条件块或调用结束。0 保留给不带激活令牌的通知。
    pub(crate) fn notify(&self) {
        let mut q = self.queue.lock().unwrap();
        if q.is_empty() {
            q.push(0);
        }
        self.cv.notify_all();
    }

    /// 取走积压的唤醒令牌。
    pub fn drain(&self) -> Vec<u64> {
        std::mem::take(&mut *self.queue.lock().unwrap())
    }

    /// 等到有唤醒到来或超时；返回是否有积压的唤醒。
    pub fn wait(&self, timeout: Duration) -> bool {
        let q = self.queue.lock().unwrap();
        if !q.is_empty() {
            return true;
        }
        let (q, _) = self.cv.wait_timeout(q, timeout).unwrap();
        !q.is_empty()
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
