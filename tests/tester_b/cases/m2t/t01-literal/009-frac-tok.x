// case: 带小数的 tok 装不进 Tokens
// stage: types
// expect: error X0321 @ 5
fn f() -> Tokens {
    const n: Tokens = 1.5tok
    return n
}
