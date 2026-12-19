// case: 嵌套 during 与 migrate（migrate 不生成函数）
// stage: lower
// expect: ok
/// 外层接口。
interface OuterDep @1 {
    fn ping() -> I64
}

/// 内层接口。
interface InnerDep @1 {
    fn pong(x: I64)
}

record StateV1 {
    n: I64
}

record StateV2 @2 {
    n: I64
    extra: I64
}

/// 嵌套 during 与迁移线。
strand NestedDuring @2 {
    need outer: OuterDep@1 optional
    need inner: InnerDep@1 optional

    keep st: StateV2 @2 = StateV2 { n: 0, extra: 1 }

    migrate from StateV1 @1 as old {
        return StateV2 { n: old.n, extra: 0 }
    }

    weave {
        log("start")
    }

    during outer {
        const v = outer.ping()
        wait 10ms
        log("outer=\{v}")
        during inner {
            inner.pong(x: 42)
        }
    }
}