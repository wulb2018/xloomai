// case: narrow 的 Result 用问号取出
// stage: lower
// expect: ok
fn f(n: I64) -> Result[U8, RangeErr] {
    const small = narrow[U8](n)?
    return ok(small)
}
