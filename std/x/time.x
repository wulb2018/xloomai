// 标准库 std.time：时钟与时长（spec/std.md 第 6 节）。

/// 一个时刻：从 1970-01-01 00:00:00 UTC 起的纳秒数。
pub record Instant {
    /// 纳秒数，之前的时刻是负数。
    unix_ns: I64
}

/// 现在的时刻（系统时钟，可能被调整，可能往回走）。
pub fn now() -> Instant {
    return Instant { unix_ns: now_ns() }
}

/// 从 `t` 到现在过了多久。系统时钟被往回调时可能是负的；量间隔请用 `monotonic`。
pub fn since(t: Instant) -> Duration {
    return from_ns(now_ns() - t.unix_ns)
}

/// 毫秒数（向零取整）。
pub fn unix_ms(t: Instant) -> I64 {
    return t.unix_ns / 1_000_000
}

/// 单调时钟的读数：从某个不确定的起点算起，不会往回走，只能用来量两次读数之间的间隔。
pub fn monotonic() -> Duration {
    return from_ns(mono_ns())
}

/// 纳秒数对应的时长。
pub native fn from_ns(ns: I64) -> Duration

/// 时长的纳秒数。
pub native fn to_ns(d: Duration) -> I64

/// 系统时钟：从 1970-01-01 00:00:00 UTC 起的纳秒数。
native fn now_ns() -> I64

/// 单调时钟的纳秒数。
native fn mono_ns() -> I64
