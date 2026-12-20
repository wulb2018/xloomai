// case: 不在线里的 during 仍报 X0170
// stage: names
// expect: error X0170 @ 5
fn f() {
    during a {
        log("x")
    }
}