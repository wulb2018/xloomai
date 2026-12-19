// case: 调用必需依赖的 fn 成员
// stage: lower
// expect: ok
/// 计算接口。
interface Calc @1 {
    fn double(x: I64) -> I64
}

/// 消费方线。
strand CalcUser @1 {
    need calc: Calc@1

    /// 调用依赖并加一。
    tool run(x: I64) -> I64 {
        return calc.double(x: x) + 1
    }
}