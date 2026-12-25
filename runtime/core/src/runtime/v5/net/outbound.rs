//! 一个 Runtime 一代出站许可。登记与封口共用短锁，等待排空不持有运行时锁。
use super::*;
use std::future::{poll_fn, Future};
use std::sync::{atomic::AtomicBool, Condvar};
use std::task::Poll;
use tokio::sync::Notify;

#[derive(Default)]
pub(in crate::runtime) struct Outbound {
    revoked: AtomicBool,
    wake: Notify,
    pending: Mutex<usize>,
    drained: Condvar,
}

/// 一次登记覆盖调用和派生的网络、解析及凭据任务，最后一个持有者退出才归还。
pub(super) struct Permit(Arc<Outbound>);

impl Outbound {
    pub(super) fn revoked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }

    pub(super) fn enter(self: &Arc<Self>) -> Option<Arc<Permit>> {
        let mut pending = self.pending.lock().unwrap();
        if self.revoked() {
            return None;
        }
        *pending += 1;
        Some(Arc::new(Permit(self.clone())))
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut pending = self.0.pending.lock().unwrap();
        *pending -= 1;
        if *pending == 0 {
            self.0.drained.notify_all();
        }
    }
}

impl Permit {
    pub(super) fn revoked(&self) -> bool {
        self.0.revoked()
    }

    pub(super) fn check(&self) -> Result<(), Failure> {
        if self.revoked() {
            Err(Failure::Closed)
        } else {
            Ok(())
        }
    }

    pub(super) async fn until<F: Future>(&self, work: F) -> Option<F::Output> {
        let mut stop = std::pin::pin!(self.0.wake.notified());
        let mut work = std::pin::pin!(work);
        poll_fn(|cx| {
            // 先登记唤醒，再读标志，覆盖首次 poll 之前和登记期间发生的撤销。
            if stop.as_mut().poll(cx).is_ready() || self.revoked() {
                return Poll::Ready(None);
            }
            work.as_mut().poll(cx).map(Some)
        })
        .await
    }

    pub(super) fn spawn(
        self: &Arc<Self>,
        work: impl Future<Output = ()> + Send + 'static,
    ) -> tokio::task::JoinHandle<()> {
        let permit = self.clone();
        io().spawn(async move {
            permit.until(work).await;
        })
    }
}

impl Runtime {
    /// 永久撤销本实例内置 Http、Live 和 Socket 的出站许可。只发起停止，不等网络排空。
    pub fn revoke_net(&self) {
        let closing = {
            let mut st = self.st();
            // 把关闭过程本身也算入排空，避免另一个线程在连接扫描前就观察到零。
            let Some(closing) = st.outbound.enter() else {
                return;
            };
            st.outbound.revoked.store(true, Ordering::Release);
            st.net_allow.clear();
            closing
        };
        closing.0.wake.notify_waiters();
        line::revoke(Arc::as_ptr(&self.inner) as usize);
    }

    /// 在管理线程等待撤销排空。未发起或超时返回 false，可用 Duration::ZERO 复核。
    pub fn wait_net_revoked(&self, wait: Duration) -> bool {
        let gate = self.st().outbound.clone();
        if !gate.revoked() {
            return false;
        }
        let pending = gate.pending.lock().unwrap();
        let (pending, _) = gate
            .drained
            .wait_timeout_while(pending, wait, |n| *n != 0)
            .unwrap();
        *pending == 0
    }
}
