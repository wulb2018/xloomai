// case: 小数不能取余
// stage: types
// expect: error X0322 @ 5
fn f() -> F64 {
    return 1.5 % 0.5
}
