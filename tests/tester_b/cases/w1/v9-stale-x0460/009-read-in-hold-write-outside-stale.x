// case: 读在 hold 里、写在 hold 外且中间有等待报警告 X0460
// stage: types
// expect: warning X0460 @ 14
/// 线。
strand S @1 {
    var count: I64 = 0

    fn f() {
        var old = 0
        hold {
            set old = count
        }
        wait 10ms
        set count = old + 1
    }
}