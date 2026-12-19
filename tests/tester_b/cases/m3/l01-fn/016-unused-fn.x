// case: 没被调用的函数也要降级
// stage: lower
// expect: ok
fn spare() -> I64 {
    return 1
}

fn f() -> I64 {
    return 2
}
