// case: Bool 可比大小（lang-05 起 false < true 合法）
// stage: types
// expect: ok
fn f() -> Bool {
    return true < false
}
