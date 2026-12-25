//! 只复制数量和状态。不读取提供方内容，也不持有任何资源句柄。
use super::Runtime;

/// 本实例 Live 和 Socket 共用的表。前四项互斥，配额按线分别限制。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConnectionCounts {
    /// 已预留，尚未发布。提前结束时可能已经归还配额。
    pub reserved: usize,
    /// 已发布，仍占配额。
    pub active: usize,
    /// 已发布且已归还配额，仍保留终态。
    pub retained: usize,
    /// 已发起关闭或撤销，表项还未释放，包括撤销中的预留。
    pub closing: usize,
    /// 实际占用的配额，包含 active 和仍占名额的 reserved。
    pub quota_used: usize,
}

/// 一类本地授权。前三项按放行次数统计，已排空的旧代不计入。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrantCounts {
    /// 允许普通操作的授权。
    pub open: usize,
    /// 只接受撤销效应的授权。
    pub undo_only: usize,
    /// 已停止接纳，仍有工作未退出的授权。
    pub draining: usize,
    /// 上述各代登记的工作总数。使用放行目录的程序在两类中各登记一次。
    pub work: usize,
}

/// 内置提供方的分组观测，各组采样时刻可以不同。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceSnapshot {
    pub connections: ConnectionCounts,
    /// 按线单独限额的普通文件读取器。EOF 仍为活动状态。
    pub readers: ConnectionCounts,
    /// 内置 Http、Live、Socket 的在途登记数，包含派生任务还未结束的调用。
    pub outbound_pending: usize,
    /// 本实例已禁止新的内置出站操作。
    pub net_revoked: bool,
    /// 撤权扫描还未返回，不计入 outbound_pending。
    pub net_revoking: bool,
    pub folders: GrantCounts,
    pub programs: GrantCounts,
    /// 由嵌入宿主显式放行的原生适配器。
    pub native: GrantCounts,
    /// 每代一个常驻事件处理任务，加上未交付的调用。
    pub events: GrantCounts,
    /// 仅计授权数，不包含启动信息。
    pub environments: GrantCounts,
    pub consoles: GrantCounts,
    pub clocks: GrantCounts,
}

impl Runtime {
    /// 读取本实例的资源用量。各把锁分别持有，结果不能作为排空凭据。
    /// 确认排空仍用 [Runtime::wait_net_revoked] 和 [crate::LocalDrain::wait]。
    pub fn resource_snapshot(&self) -> ResourceSnapshot {
        let (outbound, local) = {
            let st = self.st();
            (st.outbound.clone(), st.allowed.observation())
        };
        let (folders, programs, native, events, environments, consoles, clocks) = local.counts();
        let (outbound_pending, net_revoked, net_revoking) = outbound.observation();
        ResourceSnapshot {
            connections: super::v5::net::connection_counts(&self.inner),
            readers: super::v5::allowed::reader_counts(&self.inner),
            outbound_pending,
            net_revoked,
            net_revoking,
            folders,
            programs,
            native,
            events,
            environments,
            consoles,
            clocks,
        }
    }
}
