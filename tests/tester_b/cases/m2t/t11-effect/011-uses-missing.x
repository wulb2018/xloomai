// case: 用了 pay 但签名没写 uses
// stage: types
// expect: error X0441 @ 9
fn cost() -> I64 uses pay {
    return 1
}

fn go() -> Result[I64, OverBudget] {
    return pay cost() within 1tok
}
