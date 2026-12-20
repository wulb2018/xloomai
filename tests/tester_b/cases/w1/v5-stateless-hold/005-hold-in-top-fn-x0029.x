// case: 文件顶层函数里写 hold 报 X0029
// stage: types
// expect: error X0029 @ 5
fn f() {
    hold {
        log("no")
    }
}