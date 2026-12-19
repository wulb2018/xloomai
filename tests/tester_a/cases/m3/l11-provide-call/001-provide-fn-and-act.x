// case: provide self 同时实现接口的 fn 和 act 成员，并调用依赖的 fn 与可选依赖
// stage: lower
// expect: ok
/// 服务接口。
interface Store @1 {
    fn get() -> I64
    act add(delta: I64) -> I64 commutes
}

/// 监听接口。
interface Hook @1 {
    fn on_ready(v: I64)
}

/// 提供方线。
strand MemStore @1 {
    need hook: Hook@1 optional
    /// 提供存储接口。
    give store: Store@1

    var val: I64 = 0

    weave {
        provide store = self
    }

    during hook {
        hook.on_ready(v: val)
    }

    fn get() -> I64 {
        return val
    }

    act add(delta: I64) -> I64 commutes {
        forward {
            set val = val + delta
            return val
        }
        backward(prev) {
            set val = prev - delta
        }
    }
}