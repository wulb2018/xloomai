// case: Duration 相加和比较
// stage: lower
// expect: ok
fn f() -> Bool {
    const a = 1s + 500ms
    return a > 1s
}
