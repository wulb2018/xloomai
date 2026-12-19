// case: 泛型写在类型上的函数名字后面
// stage: syntax
// expect: ok
fn Stack.empty[T]() -> Stack[T] {
    return Stack { items: [] }
}
