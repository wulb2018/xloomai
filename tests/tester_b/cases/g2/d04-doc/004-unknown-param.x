// case: 方法文档说明了不存在的参数
// stage: syntax
// expect: error X0902 @ 5
/// 到另一个点的距离。
/// nope: 没有这个参数
pub fn (p: Point) dist(to: Point) -> F64 {}
