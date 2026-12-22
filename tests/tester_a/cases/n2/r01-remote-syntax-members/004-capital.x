// case: 004-capital
// stage: syntax
// expect: error X0020 @ 6

/// 大写 Remote 应报错。
pub interface S @1 Remote {
    /// 方法。
    fn ping() -> I64
}
