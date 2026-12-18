// case: 组合约束里出现不认识的名字
// stage: syntax
// expect: error X0120 @ 4
fn f[T: Eq + Clone](value: I64) -> I64 {
    return value
}
