// case: 织入体和 act forward 里的先读后等再写均报警告 X0460
// stage: types
// expect: warning X0460 @ 12
// expect: warning X0460 @ 19
/// 线。
strand S @1 {
    var count: I64 = 0

    weave {
        const old = count
        wait 5ms
        set count = old + 1
    }

    act bump() {
        forward {
            const old = count
            wait 5ms
            set count = old + 1
        }
        backward {
            set count = count - 1
        }
    }
}