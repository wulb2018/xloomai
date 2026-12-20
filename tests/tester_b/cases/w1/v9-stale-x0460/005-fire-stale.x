// case: 先读字段、fire 等待、再写同一字段报警告 X0460
// stage: types
// expect: warning X0460 @ 18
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
        set count = old + 1
    }
}