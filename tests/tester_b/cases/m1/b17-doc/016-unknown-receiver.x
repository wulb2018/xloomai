// case: 方法文档里的接收者名字不存在
// stage: syntax
// expect: error X0902 @ 5
/// 到另一个点的距离。
/// q: 不存在的名字
pub fn (p: Point) dist(to: Point) -> F64 {
    return to.x
}
