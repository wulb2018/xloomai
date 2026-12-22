// case: 002-before-version
// stage: syntax
// expect: error X0020 @ 6

/// remote 写在版本号前面应报错。
pub interface S remote @1 {
    /// 方法。
    fn ping() -> I64
}
