// case: Bool 不能比大小
// stage: types
// expect: error X0322 @ 5
fn f() -> Bool {
    return true < false
}
