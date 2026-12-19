// case: 只有泛型函数的模块
// stage: lower
// expect: ok
fn id[T](x: T) -> T {
    return x
}
