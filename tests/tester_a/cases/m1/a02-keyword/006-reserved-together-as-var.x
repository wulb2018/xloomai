// case: v0.2 保留字 together 不能用作变量名
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    var together = 1
}