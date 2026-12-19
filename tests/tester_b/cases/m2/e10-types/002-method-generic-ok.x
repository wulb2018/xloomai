// case: 方法沿用类型的泛型参数
// stage: names
// expect: ok
record Stack[T] {
    items: List[T]
}

fn (s: Stack[T]) top() -> Option[T] {
    return none
}
