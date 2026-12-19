// case: Result 函数里不能对 Option 用问号
// stage: types
// expect: error X0352 @ 10
choice Boom {
    boom
}

fn f() -> Result[I64, Boom] {
    const o: Option[I64] = some(1)
    return ok(o?)
}
