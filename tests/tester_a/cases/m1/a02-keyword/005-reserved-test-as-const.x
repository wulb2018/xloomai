// case: v0.2 保留字 test 不能用作常量名
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    const test = 1
}