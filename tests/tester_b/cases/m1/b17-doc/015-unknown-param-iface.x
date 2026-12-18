// case: 接口成员文档里的参数名不存在
// stage: syntax
// expect: error X0902 @ 7
/// 计数服务。
interface Count @1 {
    /// 增加计数。
    /// nope: 没有这个参数
    act bump(by: I64) -> I64
}
