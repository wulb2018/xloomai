// case: 函数文档里的参数名不存在
// stage: syntax
// expect: error X0902 @ 5
/// 增加计数。
/// nope: 没有这个参数
fn bump(by: I64) -> I64 {
    return by
}
