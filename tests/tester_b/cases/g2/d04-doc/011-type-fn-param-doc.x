// case: 类型上的函数文档说明了真实参数
// stage: syntax
// expect: ok
/// 按坐标构造。
/// x: 横坐标
/// y: 纵坐标
pub fn Point.at(x: F64, y: F64) -> Point {}
