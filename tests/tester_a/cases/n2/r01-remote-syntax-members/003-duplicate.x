// case: 003-duplicate
// stage: syntax
// expect: error X0020 @ 6

/// remote 写两次应报错。
pub interface S @1 remote remote {
    /// 方法。
    fn ping() -> I64
}
