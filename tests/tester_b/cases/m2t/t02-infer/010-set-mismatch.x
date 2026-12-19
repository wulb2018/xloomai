// case: set 的类型不符
// stage: types
// expect: error X0320 @ 6
fn f() {
    var n = 1
    set n = "a"
    log("\{n}")
}
