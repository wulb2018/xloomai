// case: fn 的签名不能写 commutes
// stage: syntax
// expect: error X0020 @ 6
/// 服务。
interface Svc @1 {
    fn value() commutes
}
