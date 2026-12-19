// case: 类型上的函数文档说明了不存在的参数
// stage: syntax
// expect: error X0902 @ 5
/// 原点。
/// x: 没有这个参数
pub fn Point.origin() -> Point {}
