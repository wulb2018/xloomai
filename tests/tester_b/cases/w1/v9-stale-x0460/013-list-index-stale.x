// case: 读 xs[i]、等待、写 xs[j] 报警告 X0460
// stage: types
// expect: warning X0460 @ 11
/// 线。
strand S @1 {
    var xs: List[I64] = [1, 2]

    fn f(i: I64, j: I64) {
        const v = xs[i]
        wait 10ms
        set xs[j] = v + 1
    }
}