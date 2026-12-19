// case: 带说明的问号不能用于 Option
// stage: types
// expect: error X0351 @ 6
fn f() -> Option[I64] {
    const o: Option[I64] = some(1)
    return some(o ? "没有")
}
