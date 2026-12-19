// case: 泛型类型的方法直接沿用类型参数
// stage: syntax
// expect: ok
fn (s: Stack[T]) top() -> Option[T] {
    return s.items
}
