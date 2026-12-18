// case: lambda 的主体不能是块
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    const g = |x| {
        return x
    }
}
