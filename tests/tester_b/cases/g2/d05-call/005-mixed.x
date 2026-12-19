// case: 方法调用的两个参数里有一个没写名字
// stage: syntax
// expect: error X0201 @ 5
fn f() {
    a.shift(1.0, dy: 2.0)
}
