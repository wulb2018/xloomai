// case: 错误类型都在签名里时可以用问号
// stage: types
// expect: ok
fn f() -> Result[I64, RangeErr] {
    const r: Result[I64, RangeErr] = ok(1)
    return ok(r?)
}
