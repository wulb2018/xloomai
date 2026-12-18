// case: 调用结果再取下标，不能放在可撤销赋值的左边
// stage: syntax
// expect: error X0405 @ 5
fn f() {
    f()[0] <~ 1
}
