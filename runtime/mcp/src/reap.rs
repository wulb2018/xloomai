//! 每条连接的回收凭据独立于可用性和 RPC 的完成状态。

use crate::{after, lock, Link, Server};
use std::{
    process::ExitStatus,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReapStatus {
    /// 此次等待到期，后台仍在清理。可以再等。
    Pending,
    /// 已取得主进程退出状态，受管组为空，三个管道线程均已 join。
    Reaped(ExitStatus),
    /// 回收证据不完整，或者为无法确认远端退出的 HTTP。这是终态。
    Uncertain,
}

/// 可复制给多个等待方，释放 Server 后继续有效。丢弃凭据不会取消清理。
#[derive(Clone)]
pub struct ReapTicket(Arc<(Mutex<ReapStatus>, Condvar)>);

impl ReapTicket {
    pub(crate) fn new(status: ReapStatus) -> Self {
        Self(Arc::new((Mutex::new(status), Condvar::new())))
    }

    pub(crate) fn finish(&self, status: ReapStatus) {
        let (result, ready) = &*self.0;
        *lock(result) = status;
        ready.notify_all();
    }

    /// 零时限只取当前状态，超时不消耗凭据，也不重置停止宽限期。
    pub fn wait(&self, limit: Duration) -> ReapStatus {
        let until = after(limit);
        let (result, ready) = &*self.0;
        let mut state = lock(result);
        while *state == ReapStatus::Pending {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = ready
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        *state
    }
}

impl Server {
    /// 非阻塞取消专用连接，返回可多次等待的回收凭据。HTTP 不发送额外请求。
    pub fn abort_and_reap(&self) -> ReapTicket {
        self.abort();
        match &self.0.link {
            Link::Pipe(p) => p.ticket(),
            Link::Web(_) => ReapTicket::new(ReapStatus::Uncertain),
        }
    }

    /// 等价于 abort_and_reap().wait(limit)。重复调用不会重新启动子进程清理。
    pub fn stop_and_wait(&self, limit: Duration) -> ReapStatus {
        self.abort_and_reap().wait(limit)
    }
}
