// case: 数字不能当函数调用
// stage: types
// expect: error X0331 @ 6
fn f() -> I64 {
    const n = 1
    return n()
}
