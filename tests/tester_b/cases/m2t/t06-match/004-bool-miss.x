// case: Bool 漏了 false
// stage: types
// expect: error X0310 @ 5
fn f(b: Bool) -> I64 {
    match b {
        true => {
            return 1
        }
    }
}
