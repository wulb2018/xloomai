// case: 返回 Result 的函数里用问号
// stage: lower
// expect: ok
fn f(n: I64) -> Result[U8, RangeErr] {
    const small = narrow[U8](n)?
    return ok(small)
}
