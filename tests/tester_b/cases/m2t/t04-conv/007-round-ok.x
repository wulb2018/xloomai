// case: round 把小数取成整数
// stage: types
// expect: ok
fn f(x: F64) -> Result[I64, RangeErr] {
    return round(x: x)
}
