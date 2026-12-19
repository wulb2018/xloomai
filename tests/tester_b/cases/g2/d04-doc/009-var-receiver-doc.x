// case: 文档可以说明 var 接收者
// stage: syntax
// expect: ok
/// 平移。
/// p: 被移动的点
pub fn (var p: Point) shift(dx: F64, dy: F64) {}
