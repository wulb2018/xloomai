// case: and、or、not 用于 Bool
// stage: types
// expect: ok
fn f() -> Bool {
    return (true and false) or not false
}
