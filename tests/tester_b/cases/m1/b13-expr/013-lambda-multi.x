// case: lambda 可以有多个参数
// stage: syntax
// expect: ok
fn f() {
    const add = |a, b| a + b
    return add
}
