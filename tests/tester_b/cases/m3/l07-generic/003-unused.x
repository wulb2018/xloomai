// case: 没被用到的泛型函数
// stage: lower
// expect: ok
fn id[T](x: T) -> T {
    return x
}

fn f() -> I64 {
    return 1
}
