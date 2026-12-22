// case: ro6-wait-point-stale-field
// stage: types
// expect: warning X0460 @ 26

/// 接口。
pub interface W @1 {
    /// 运行。
    fn f() -> I64
}

/// 主控。
strand M @1 {
    need w: W@1 optional
    var x: I64 = 0

    /// 跨等待点读写字段报 X0460。
    tool stale_across_replace() -> I64 uses reweave {
        const before = x
        const r = reweave {
            replace w with "a.xs"
        }
        const ok_flag = match r {
            ok(_) => 1
            err(_) => 0
        }
        set x = before + ok_flag
        return x
    }
}
