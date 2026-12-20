// case: after quiet 与无等待点时不报 X0460
// stage: types
// expect: ok
/// 通知接口。
interface Notify @1 {
    fn send(n: I64) uses fire
}

/// 线。
strand S @1 {
    need n: Notify@1
    var count: I64 = 0

    fn f() uses fire {
        const old = count
        fire n.send(old)
            compensate none
            after quiet
        set count = old + 1
    }
}