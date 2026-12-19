// case: if、else if、else
// stage: lower
// expect: ok
fn f(n: I64) -> I64 {
    if n > 0 {
        return 1
    } else if n < 0 {
        return -1
    } else {
        return 0
    }
}
