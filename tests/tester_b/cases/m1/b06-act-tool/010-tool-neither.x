// case: 工具可以既没有 draft 也没有 apply
// stage: syntax
// expect: ok
/// 一条线。
strand Demo @1 {
    /// 直接返回。
    tool current() -> I64 {
        return 1
    }
}
