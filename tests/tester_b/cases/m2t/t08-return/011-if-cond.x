// case: if 的条件必须是 Bool
// stage: types
// expect: error X0320 @ 5
fn f() {
    if 1 {
        log("x")
    }
}
