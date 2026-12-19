// case: 接着用问号时签名里要有 OverBudget
// stage: types
// expect: error X0350 @ 14
fn cost() -> I64 uses pay {
    return 1
}

choice Boom {
    boom
}

fn go() -> Result[I64, Boom] uses pay {
    const r = pay cost() within 1tok
    return ok(r?)
}
