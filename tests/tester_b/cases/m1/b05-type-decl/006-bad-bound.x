// case: 泛型约束不能是 Eq、Order、Hash 以外的名字
// stage: syntax
// expect: error X0120 @ 4
fn f[T: Clone](value: I64) -> I64 {
    return value
}
