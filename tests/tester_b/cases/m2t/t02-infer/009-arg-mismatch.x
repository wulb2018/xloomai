// case: 参数类型不符
// stage: types
// expect: error X0320 @ 9
fn take(s: String) {
    log(s)
}

fn f() {
    take(s: 1)
}
