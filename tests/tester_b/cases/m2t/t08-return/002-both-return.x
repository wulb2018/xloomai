// case: 两条分支都 return 就通过
// stage: types
// expect: ok
fn f(b: Bool) -> I64 {
    if b {
        return 1
    } else {
        return 2
    }
}
