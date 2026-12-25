use std.os

/// 离线核对两份完整快照。参数和结果均可通过 x run --json 传递。
strand Diff @1 {
    /// 返回新增、缺少、元数据变化和同名冲突。不访问磁盘。
    /// baseline: 原快照
    /// current: 后续完整快照
    tool compare(baseline: os.Listing, current: os.Listing) -> Result[os.Delta, os.ScanError] {
        return baseline.compare(current)
    }

    /// 继续处理一条通知或一次等待超时。
    /// pending: 上次待处理状态
    /// hint: 本次观察结果
    /// now_ms: 同一观察期的单调毫秒数
    tool decide(pending: os.Pending, hint: os.Hint, now_ms: I64) -> os.Decision {
        return pending.decide(hint: hint, now_ms: now_ms)
    }
}
