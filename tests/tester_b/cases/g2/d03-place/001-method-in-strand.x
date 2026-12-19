// case: 方法写在线里
// stage: syntax
// expect: error X0025 @ 6
/// 一条线。
strand Demo @1 {
    fn (p: Point) dist(to: Point) -> F64 {}
}
