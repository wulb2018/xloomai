// case: 公开的泛型方法缺少文档
// stage: syntax
// expect: error X0901 @ 4
pub fn (s: Stack[T]) top() -> Option[T] {}
