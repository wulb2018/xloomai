// case: wait 后面必须是 Duration
// stage: types
// expect: error X0320 @ 5
fn f() {
    wait 100
}
