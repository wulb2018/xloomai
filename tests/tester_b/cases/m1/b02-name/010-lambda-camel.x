// case: lambda 参数必须是 snake_case
// stage: syntax
// expect: error X0103 @ 5
fn f() {
    const g = |Bad| Bad
    return g
}
