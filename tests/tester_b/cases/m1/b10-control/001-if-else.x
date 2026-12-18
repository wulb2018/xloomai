// case: if、else if 和 else
// stage: syntax
// expect: ok
fn f(count: I64, paused: Bool) {
    if count > 10 and not paused {
        return 1
    } else if count == 0 {
        return 2
    } else {
        return 3
    }
}
