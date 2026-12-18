// case: 工具文档里的参数名不存在
// stage: syntax
// expect: error X0902 @ 7
/// 一条线。
strand Demo @1 {
    /// 写成给定值。
    /// nope: 没有这个参数
    tool reset(by: I64) {
        return by
    }
}
