// case: K1 C1 migrate 里 wait/together/调用等待函数/do/pay/fire/<~ 报 X0442
// stage: types
// expect: error X0442 @ 18
// expect: error X0442 @ 19
// expect: error X0442 @ 22

/// 等待辅助函数。
fn slow() -> I64 {
    wait 10ms
    return 1
}

/// migrate 禁用等待与效应。
strand NoWaitMig @2 {
    keep k: I64 = 0

    migrate k from I32 as old {
        wait 10ms
        const t = together {
            a: 1
        }
        const s = slow()
        return widen(old) + t.a + s
    }

    weave {
        log("\{k}")
    }
}
