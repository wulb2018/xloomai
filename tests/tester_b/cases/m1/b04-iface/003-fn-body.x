// case: 接口里的 fn 不能写函数体
// stage: syntax
// expect: error X0020 @ 6
/// 服务。
interface Svc @1 {
    fn value() -> I64 {
        return 1
    }
}
