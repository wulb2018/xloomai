// case: 公开的 var 方法写了文档
// stage: syntax
// expect: ok
/// 平移。
pub fn (var p: Point) shift(dx: F64, dy: F64) {}
