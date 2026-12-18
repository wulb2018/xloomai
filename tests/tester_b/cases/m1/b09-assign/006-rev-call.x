// case: 可撤销赋值的左边不能是调用
// stage: syntax
// expect: error X0405 @ 5
fn f() {
    f() <~ 1
}
