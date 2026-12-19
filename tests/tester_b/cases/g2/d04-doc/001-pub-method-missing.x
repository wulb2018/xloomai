// case: 公开的方法缺少文档
// stage: syntax
// expect: error X0901 @ 4
pub fn (p: Point) dist(to: Point) -> F64 {}
