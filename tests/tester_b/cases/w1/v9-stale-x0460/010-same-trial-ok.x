// case: 读、等、写都在同一个 trial 里不报 X0460
// stage: types
// expect: ok
/// 线。
strand S @1 {
    var count: I64 = 0

    fn f() {
        trial {
            const old = count
            wait 10ms
            set count = old + 1
        }
    }
}