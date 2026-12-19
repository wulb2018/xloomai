// case: 并列类型写在 Result 的错误部分以外
// stage: types
// expect: error X0325 @ 4
fn f(x: I64 | String) {
    log("x")
}
