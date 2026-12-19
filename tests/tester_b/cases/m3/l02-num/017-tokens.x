// case: Tokens 相加和比较
// stage: lower
// expect: ok
fn f() -> Bool {
    const a = 10tok + 5tok
    return a == 15tok
}
