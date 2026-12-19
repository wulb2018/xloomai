// case: 同一个参数写了两次
// stage: types
// expect: error X0202 @ 10
// expect: error X0203 @ 10
fn add(a: I64, b: I64) -> I64 {
    return a + b
}

fn f() -> I64 {
    return add(a: 1, a: 2)
}
