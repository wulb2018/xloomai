// case: 只写 Option 缺少类型参数
// stage: types
// expect: error X0325 @ 4
fn f(x: Option) {
    log("x")
}
