// case: 两个函数互相调用
// stage: lower
// expect: ok
fn even(n: I64) -> Bool {
    if n == 0 {
        return true
    }
    return odd(n: n - 1)
}

fn odd(n: I64) -> Bool {
    if n == 0 {
        return false
    }
    return even(n: n - 1)
}

fn f() -> Bool {
    return even(n: 4)
}
