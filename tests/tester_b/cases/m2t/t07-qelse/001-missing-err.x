// case: 问号传出的错误不在签名里
// stage: types
// expect: error X0350 @ 10
choice Boom {
    boom
}

fn f() -> Result[I64, Boom] {
    const r: Result[I64, RangeErr] = ok(1)
    return ok(r?)
}
