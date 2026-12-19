// case: 同一种预算写了两次
// stage: types
// expect: error X0422 @ 9
fn cost() -> I64 uses pay {
    return 1
}

fn go() -> Result[I64, OverBudget] uses pay {
    return pay cost() within 1tok, 2tok
}
