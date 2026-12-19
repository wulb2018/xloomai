// case: 泛型参数能找到
// stage: names
// expect: ok
fn id[T](value: T) -> T {
    return value
}
