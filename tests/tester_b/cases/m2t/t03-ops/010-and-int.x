// case: and 不能用于整数
// stage: types
// expect: error X0320 @ 5
fn f() -> Bool {
    return 1 and 0
}
