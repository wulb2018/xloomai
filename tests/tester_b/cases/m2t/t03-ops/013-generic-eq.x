// case: 泛型参数没有 Eq 约束时不能比较
// stage: types
// expect: error X0322 @ 5
fn same[T](a: T, b: T) -> Bool {
    return a == b
}
