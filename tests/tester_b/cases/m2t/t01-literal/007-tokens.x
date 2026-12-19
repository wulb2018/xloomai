// case: 整数 tok 是 Tokens
// stage: types
// expect: ok
fn f() -> Bool {
    const a = 2000tok
    const b: Tokens = 1tok
    return a == b
}
