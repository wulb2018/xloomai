// case: 多个参数里有一个没写名字
// stage: syntax
// expect: error X0201 @ 5
fn f() {
    g(1, y: 2)
}
