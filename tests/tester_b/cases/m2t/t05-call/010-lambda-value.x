// case: lambda 不能存进变量
// stage: types
// expect: error X0174 @ 6
// expect: error X0331 @ 6
fn f() {
    const g = |x| x
    log("x")
}
