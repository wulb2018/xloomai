// case: 函数不能当作值
// stage: types
// expect: error X0331 @ 9
fn id(n: I64) -> I64 {
    return n
}

fn f() -> I64 {
    return id
}
