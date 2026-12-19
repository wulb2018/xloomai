// case: 接口不能当作普通类型
// stage: types
// expect: error X0325 @ 10
/// 画布。
interface Canvas @1 {
    /// 宽度。
    fn width() -> I64
}

fn f(c: Canvas) {
    log("x")
}
