// case: 不能 set for 变量
// stage: types
// expect: error X0712 @ 6
fn f() {
    for n in 0..2 {
        set n = 1
        log("\{n}")
    }
}
