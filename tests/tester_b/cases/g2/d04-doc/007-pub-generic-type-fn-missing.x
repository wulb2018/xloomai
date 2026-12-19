// case: 公开的泛型类型上的函数缺少文档
// stage: syntax
// expect: error X0901 @ 4
pub fn Stack.empty[T]() -> Stack[T] {}
