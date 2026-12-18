// case: lambda 可以没有参数
// stage: syntax
// expect: ok
fn f() {
    const g = || 1
    return g
}
