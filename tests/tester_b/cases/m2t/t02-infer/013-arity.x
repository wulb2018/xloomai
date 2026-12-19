// case: 类型参数个数不对
// stage: types
// expect: error X0325 @ 4
fn f(xs: List[I64, I64]) {
    log("x")
}
