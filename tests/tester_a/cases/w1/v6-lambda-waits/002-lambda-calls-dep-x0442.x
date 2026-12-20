// case: lambda 里调用依赖的成员报 X0442
// stage: types
// expect: error X0442 @ 13
/// 外部接口。
interface Svc @1 {
    fn calc(x: I64) -> I64
}

/// 线。
strand S @1 {
    need svc: Svc@1
    fn run(xs: List[I64]) -> List[I64] {
        return xs.map(|x| svc.calc(x))
    }
}