// case: 保留字 match 不能用作常量名
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    const match = 1
}