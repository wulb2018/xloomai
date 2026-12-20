// case: 先读字段、调用会等待的本线 fn、再写同一字段报警告 X0460
// stage: types
// expect: warning X0460 @ 15
/// 线。
strand S @1 {
    var count: I64 = 0

    fn pause() {
        wait 5ms
    }

    fn f() {
        const old = count
        pause()
        set count = old + 1
    }
}