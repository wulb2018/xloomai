// case: lambda 里写 pay 只报一个 X0442（不重复）
// stage: types
// expect: error X0442 @ 13
/// 模型接口。
interface Model @1 {
    fn ask(q: String) -> String uses pay
}

/// 线。
strand S @1 {
    need m: Model@1
    fn run(xs: List[String]) -> List[Result[String, OverBudget]] uses pay {
        return xs.map(|q| pay m.ask(q) within 100tok)
    }
}