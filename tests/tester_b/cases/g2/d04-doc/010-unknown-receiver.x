// case: 方法文档说明了不存在的接收者名
// stage: syntax
// expect: error X0902 @ 5
/// 到另一个点的距离。
/// q: 不存在的名字
pub fn (p: Point) dist(to: Point) -> F64 {}
