// case: 先读字段、调依赖、再写同一字段报警告 X0460
// stage: types
// expect: warning X0460 @ 17
/// 外部接口。
interface Svc @1 {
    fn work(x: I64) -> I64
}

/// 线。
strand S @1 {
    need svc: Svc@1
    var count: I64 = 0

    fn f() {
        const old = count
        const d = svc.work(old)
        set count = old + d
    }
}