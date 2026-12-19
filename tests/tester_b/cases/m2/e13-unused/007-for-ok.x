// case: for 变量没用到不报
// stage: names
// expect: ok
fn f() {
    for item in [1, 2] {
        log("x")
    }
}
