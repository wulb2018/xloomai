// case: 公开的类型上的函数缺少文档
// stage: syntax
// expect: error X0901 @ 4
pub fn Point.origin() -> Point {}
