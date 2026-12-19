// case: 问号用在普通值上
// stage: types
// expect: error X0351 @ 6
fn f() -> Result[I64, RangeErr] {
    const n = 1
    return ok(n?)
}
