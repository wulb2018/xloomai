// case: 005-act-and-pay-errors
// stage: types
// expect: error X0490 @ 10
// expect: error X0490 @ 12
// expect: error X0490 @ 14

/// 没有任何线使用的 remote 接口也会检查 act 与 uses pay。
pub interface Bad @1 remote {
    /// act 不允许。
    act step(x: I64) -> I64
    /// uses pay 不允许。
    fn bill(x: I64) -> I64 uses pay
    /// uses pay, fire 也不允许。
    fn both(x: I64) -> I64 uses pay, fire
}
