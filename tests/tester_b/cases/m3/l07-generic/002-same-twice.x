// case: 同一个实例用两次
// stage: lower
// expect: ok
fn id[T](x: T) -> T {
    return x
}

fn f() -> I64 {
    return id(x: 1) + id(x: 2)
}
