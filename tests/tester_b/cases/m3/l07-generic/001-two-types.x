// case: 泛型函数用两种类型调用
// stage: lower
// expect: ok
fn id[T](x: T) -> T {
    return x
}

fn f() -> I64 {
    return id(x: 1)
}

fn g() -> String {
    return id(x: "a")
}
