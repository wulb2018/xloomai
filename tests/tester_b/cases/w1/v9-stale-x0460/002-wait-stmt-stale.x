// case: 先读字段、wait 等待、再写同一字段报警告 X0460
// stage: types
// expect: warning X0460 @ 11
/// 线。
strand S @1 {
    var count: I64 = 0

    fn f() {
        const old = count
        wait 10ms
        set count = old + 1
    }
}