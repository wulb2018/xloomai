// case: 线的成员顺序任意
// stage: syntax
// expect: ok
/// 一条线。
strand Demo @1 {
    weave {
        provide svc = self
    }
    const limit = 3
    var n: I64 = 0
    fn current() -> I64 {
        return n
    }
    need dep: Dep@1 optional
    /// 对外的服务。
    give svc: Svc@1
}
