// case: 公开的方法写了文档
// stage: syntax
// expect: ok
/// 到另一个点的距离。
pub fn (p: Point) dist(to: Point) -> F64 {
    return p.x - to.x
}
