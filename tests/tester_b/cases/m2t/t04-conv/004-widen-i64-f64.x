// case: I64 不能 widen 到 F64
// stage: types
// expect: error X0130 @ 5
fn f(n: I64) -> F64 {
    return widen(n)
}
