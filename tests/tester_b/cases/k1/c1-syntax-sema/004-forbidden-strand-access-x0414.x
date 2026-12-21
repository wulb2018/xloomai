// case: K1 C1 migrate 里使用线的 var/keep/fn/act/tool/dep/self（含 lambda 内）报 X0414
// stage: types
// expect: error X0414 @ 22
// expect: error X0414 @ 23
// expect: error X0414 @ 24
// expect: error X0414 @ 25
// expect: error X0414 @ 26

/// 接口。
interface Dep @1 {
    fn get() -> I64
}

/// migrate 禁用线成员测试。
strand NoStrandRef @2 {
    need d: Dep@1
    var v: I64 = 1
    keep k: I64 = 2
    keep k2: I64 = 3

    migrate k from I32 as old {
        const a = v
        const b = k2
        const c = helper()
        const xs = [1].map(|x| x + v)
        const e = d.get()
        return widen(old) + a + b + c + xs.len() + e
    }

    fn helper() -> I64 {
        return 1
    }

    weave {
        log("\{k}")
    }
}
