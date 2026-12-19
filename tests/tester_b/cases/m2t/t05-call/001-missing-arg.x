// case: 缺少参数
// stage: types
// expect: error X0202 @ 9
fn add(a: I64, b: I64) -> I64 {
    return a + b
}

fn f() -> I64 {
    return add(a: 1)
}
