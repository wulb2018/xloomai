//! 一个 Runtime 一代出站许可。登记与封口共用短锁，等待排空不持有运行时锁。
use super::*;
use std::future::{poll_fn, Future};
use std::sync::{atomic::AtomicBool, Condvar};
use std::task::Poll;
use tokio::sync::Notify;

#[derive(Default)]
pub(in crate::runtime) struct Outbound {
    pub(super) connections: resources::Parent<Connection>,
    revoked: AtomicBool,
    wake: Notify,
    pending: Mutex<Pending>,
    drained: Condvar,
}

#[derive(Default)]
struct Pending {
    work: usize,
    scanning: bool,
}

impl Pending {
    fn drained(&self) -> bool {
        self.work == 0 && !self.scanning
    }
}

/// 扫描也阻止排空，单独登记以免多算一次出站调用。
struct Scan(Arc<Outbound>);

impl Drop for Scan {
    fn drop(&mut self) {
        let mut pending = self.0.pending.lock().unwrap();
        pending.scanning = false;
        if pending.drained() {
            self.0.drained.notify_all();
        }
    }
}

/// 一次登记覆盖调用和派生的网络、解析及凭据任务，最后一个持有者退出才归还。
pub(in crate::runtime::v5) struct Permit(Arc<Outbound>);

impl Default for resources::Parent<Connection> {
    fn default() -> Self {
        Self::new(&CONNECTIONS)
    }
}

impl Outbound {
    pub(in crate::runtime) fn observation(&self) -> (usize, bool, bool) {
        let pending = self.pending.lock().unwrap();
        (pending.work, self.revoked(), pending.scanning)
    }

    fn begin_revoke(self: &Arc<Self>) -> Option<Scan> {
        let mut pending = self.pending.lock().unwrap();
        if self.revoked.swap(true, Ordering::AcqRel) {
            return None;
        }
        pending.scanning = true;
        Some(Scan(self.clone()))
    }

    pub(in crate::runtime::v5) fn revoked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }

    pub(in crate::runtime::v5) fn enter(self: &Arc<Self>) -> Option<Arc<Permit>> {
        let mut pending = self.pending.lock().unwrap();
        if self.revoked() {
            return None;
        }
        pending.work += 1;
        Some(Arc::new(Permit(self.clone())))
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut pending = self.0.pending.lock().unwrap();
        pending.work -= 1;
        if pending.drained() {
            self.0.drained.notify_all();
        }
    }
}

impl Permit {
    pub(super) fn connections(&self) -> &resources::Parent<Connection> {
        &self.0.connections
    }

    pub(in crate::runtime::v5) fn revoked(&self) -> bool {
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
        let (closing, endpoints) = {
            let mut st = self.st();
            // 把关闭过程本身也算入排空，避免另一个线程在连接扫描前就观察到零。
            let Some(closing) = st.outbound.begin_revoke() else {
                return;
            };
            st.net_allow.clear();
            (closing, st.allowed.endpoints())
        };
        for site in endpoints {
            site.revoke_endpoint();
        }
        closing.0.wake.notify_waiters();
        closing.0.connections.revoke();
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
            .wait_timeout_while(pending, wait, |n| !n.drained())
            .unwrap();
        pending.drained()
    }
}
