// case: 方法写在接口里
// stage: syntax
// expect: error X0025 @ 6
/// 计数服务。
interface Count @1 {
    fn (p: Point) dist(to: Point) -> F64
}
