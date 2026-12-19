// case: 接口里不带接收者的函数签名不报错
// stage: syntax
// expect: ok
/// 计数服务。
interface Count @1 {
    fn value() -> I64
}
