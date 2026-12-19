// case: 类型上的函数可以给泛型加约束
// stage: syntax
// expect: ok
fn Stack.empty[T: Eq]() -> Stack[T] {}
