// case: 泛型函数里调用另一个泛型函数
// stage: lower
// expect: ok
fn id[T](x: T) -> T {
    return x
}

fn wrap[T](x: T) -> T {
    return id(x: x)
}

fn f() -> I64 {
    return wrap(x: 4)
}
