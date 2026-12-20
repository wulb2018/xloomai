// case: if 的一条分支有等待点就报警告 X0460
// stage: types
// expect: warning X0460 @ 13
/// 线。
strand S @1 {
    var count: I64 = 0

    fn f(flag: Bool) {
        const old = count
        if flag {
            wait 10ms
        }
        set count = old + 1
    }
}