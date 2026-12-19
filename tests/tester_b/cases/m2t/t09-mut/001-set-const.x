// case: 不能 set 常量
// stage: types
// expect: error X0712 @ 6
fn f() {
    const n = 1
    set n = 2
    log("\{n}")
}
