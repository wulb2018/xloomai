// case: 循环里上一轮读、等待、下一轮写报警告 X0460
// stage: types
// expect: warning X0460 @ 13
/// 线。
strand S @1 {
    var count: I64 = 0

    fn f() {
        var acc = 0
        for i in 0..3 {
            set acc = acc + count + i
            wait 5ms
            set count = acc
        }
    }
}