// case: 文档里的参数名对应真实参数，中文说明里的冒号不算参数
// stage: syntax
// expect: ok
/// 增加计数。
/// 注意: 这里的冒号不是参数
/// by: 增加多少
fn bump(by: I64) -> I64 {
    return by
}
