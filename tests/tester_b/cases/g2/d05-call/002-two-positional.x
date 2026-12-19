// case: 方法调用有两个参数时都不写名字
// stage: syntax
// expect: error X0201 @ 5
fn f() {
    a.shift(1.0, 2.0)
}
