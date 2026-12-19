// case: pay 的结果带上 OverBudget
// stage: types
// expect: ok
fn cost() -> I64 uses pay {
    return 1
}

fn go() -> Result[I64, OverBudget] uses pay {
    return pay cost() within 1tok, 1s
}
