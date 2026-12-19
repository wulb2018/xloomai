// case: 只有一个参数时可以不写名字
// stage: types
// expect: ok
fn id(n: I64) -> I64 {
    return n
}

fn f() -> I64 {
    return id(1)
}
