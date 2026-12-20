// case: 先读字段、pay 等待、再写同一字段报警告 X0460
// stage: types
// expect: warning X0460 @ 17
/// 模型接口。
interface Model @1 {
    fn ask(q: String) -> I64 uses pay
}

/// 线。
strand S @1 {
    need m: Model@1
    var count: I64 = 0

    fn f() -> Result[I64, OverBudget] uses pay {
        const old = count
        const d = (pay m.ask("hi") within 100tok)?
        set count = old + d
        return ok(count)
    }
}