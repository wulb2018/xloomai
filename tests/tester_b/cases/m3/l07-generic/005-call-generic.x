// case: 泛型函数里调用另一个泛型函数
// stage: lower
// expect: ok
fn id[T](x: T) -> T {
    return x
}

fn forward_id[T](x: T) -> T {
    return id(x: x)
}

fn f() -> I64 {
    return forward_id(x: 4)
}
