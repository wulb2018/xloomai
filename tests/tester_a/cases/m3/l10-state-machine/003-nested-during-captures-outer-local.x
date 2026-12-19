// case: 嵌套 during 块捕获外层 during 块的局部变量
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

/// 嵌套 during 捕获外层局部变量。
strand CaptureOuter @1 {
    need outer: OuterDep@1 optional
    need inner: InnerDep@1 optional

    during outer {
        const v = outer.ping()
        during inner {
            inner.pong(x: v)
        }
    }
}
