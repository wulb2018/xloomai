// case: 三个参数中间那个没写名字
// stage: syntax
// expect: error X0201 @ 5
fn f() {
    g(x: 1, 2, z: 3)
}
