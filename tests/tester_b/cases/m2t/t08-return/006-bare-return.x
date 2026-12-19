// case: 有返回类型却写了不带值的 return
// stage: types
// expect: error X0320 @ 5
fn f() -> I64 {
    return
}
