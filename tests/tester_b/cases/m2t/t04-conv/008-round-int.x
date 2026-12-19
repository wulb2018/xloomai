// case: round 不能用在整数上
// stage: types
// expect: error X0320 @ 5
fn f(n: I64) -> Result[I64, RangeErr] {
    return round(x: n)
}
