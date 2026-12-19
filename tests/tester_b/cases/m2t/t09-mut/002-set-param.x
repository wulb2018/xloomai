// case: 不能 set 参数
// stage: types
// expect: error X0712 @ 5
fn f(n: I64) {
    set n = 2
    log("\{n}")
}
