// case: 公开的 var 方法缺少文档
// stage: syntax
// expect: error X0901 @ 4
pub fn (var p: Point) shift(dx: F64, dy: F64) {}
