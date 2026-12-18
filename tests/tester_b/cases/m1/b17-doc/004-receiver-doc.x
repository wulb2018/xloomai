// case: 方法的文档可以说明接收者
// stage: syntax
// expect: ok
/// 到另一个点的距离。
/// p: 起点
/// to: 终点
pub fn (p: Point) dist(to: Point) -> F64 {
    return p.x - to.x
}
