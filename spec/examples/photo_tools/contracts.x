// 包 photo_tools 的根模块 photo_tools：几根线共用的接口。

/// 审计日志。
pub interface Audit @1 {
    /// 记一条日志。
    fn note(text: String)
}

/// 统计指标。
pub interface Metrics @1 {
    /// 记一次事件。和其他线的记录可以任意交换顺序。
    act track(name: String) commutes
}

/// 提亮服务。
pub interface Brightener @1 {
    /// 当前的提亮档位。
    fn level() -> U8
}
