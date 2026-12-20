// case: 先读字段、together 等待、再写同一字段报警告 X0460
// stage: types
// expect: warning X0460 @ 14
/// 线。
strand S @1 {
    var count: I64 = 0

    fn f() {
        const old = count
        const r = together {
            a: 1
            b: 2
        }
        set count = old + r.a + r.b
    }
}