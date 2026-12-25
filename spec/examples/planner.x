use std.jobs

/// 只计算恢复计划，不在后台注册任务。
strand Planner @1 {
    /// 每隔一分钟执行，错过时按从早到晚的顺序最多补四次。
    /// origin_ms: 周期开始时的 UTC 毫秒数
    /// now_ms: 当前 UTC 毫秒数
    /// through: 已经完成的最后一个槽号，首次为负一
    tool catch_up(origin_ms: I64, now_ms: I64, through: I64) -> Option[jobs.Batch] {
        const rule = jobs.Schedule {
            origin_ms: origin_ms,
            interval_ms: 60000,
            policy: jobs.Missed.bounded(4),
        }
        return rule.due(now_ms: now_ms, through: through)
    }

    /// 只在身份与记录一致时建议下一步。真实执行前仍须监督者核实。
    /// intent: 本次已核对的任务意图
    /// progress: 上次持久化的完整进度
    /// current: 监督者重新确认的登记
    tool resume(
        intent: jobs.Intent,
        progress: jobs.Progress,
        current: jobs.Lease,
    ) -> jobs.Recovery {
        return progress.recover(intent: intent, current: current)
    }
}
