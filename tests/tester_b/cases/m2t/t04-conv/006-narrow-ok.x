// case: narrow 返回 Result
// stage: types
// expect: ok
fn f(n: I64) -> Result[U8, RangeErr] {
    return narrow[U8](n)
}
