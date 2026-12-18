// case: 接口里可以写 fn、act、commutes 和 uses
// stage: syntax
// expect: ok
/// 计数服务。
interface Count @1 {
    fn value() -> I64
    fn write(text: String) uses pay, fire
    fn ping() uses fire
    /// 增加计数。
    /// by: 增加多少
    act bump(by: I64) -> I64 commutes
    act clear()
}
