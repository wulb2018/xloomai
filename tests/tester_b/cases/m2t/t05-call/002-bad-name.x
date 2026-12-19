// case: 参数名不存在
// stage: types
// expect: error X0202 @ 10
// expect: error X0203 @ 10
fn add(a: I64, b: I64) -> I64 {
    return a + b
}

fn f() -> I64 {
    return add(a: 1, c: 2)
}
