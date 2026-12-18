// case: 接口里的 act 不能写函数体
// stage: syntax
// expect: error X0020 @ 6
/// 服务。
interface Svc @1 {
    act bump(by: I64) commutes {
        forward {
            return by
        }
        backward {
            return by
        }
    }
}
