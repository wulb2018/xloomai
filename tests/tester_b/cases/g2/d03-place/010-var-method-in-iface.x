// case: 会修改接收者的方法写在接口里
// stage: syntax
// expect: error X0025 @ 6
/// 计数服务。
interface Count @1 {
    fn (var p: Point) shift(dx: F64, dy: F64)
}
