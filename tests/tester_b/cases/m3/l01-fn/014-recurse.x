// case: 递归调用
// stage: lower
// expect: ok
fn fact(n: I64) -> I64 {
    if n <= 1 {
        return 1
    }
    return n * fact(n: n - 1)
}

fn f() -> I64 {
    return fact(n: 4)
}
