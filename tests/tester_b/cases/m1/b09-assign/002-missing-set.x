// case: 修改变量漏写 set
// stage: syntax
// expect: error X0102 @ 6
fn f() {
    var count = 0
    count = count + 1
}
