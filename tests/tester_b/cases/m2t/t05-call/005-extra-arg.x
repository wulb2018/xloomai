// case: 多出来的参数
// stage: types
// expect: error X0203 @ 9
fn id(n: I64) -> I64 {
    return n
}

fn f() -> I64 {
    return id(n: 1, extra: 2)
}
