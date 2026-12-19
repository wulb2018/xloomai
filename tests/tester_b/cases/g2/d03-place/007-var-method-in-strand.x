// case: 会修改接收者的方法写在线里
// stage: syntax
// expect: error X0025 @ 6
/// 一条线。
strand Demo @1 {
    fn (var p: Point) shift(dx: F64, dy: F64) {}
}
