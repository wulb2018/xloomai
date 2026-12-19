// case: match 当作表达式
// stage: lower
// expect: ok
fn f(b: Bool) -> I64 {
    const n = match b {
        true => 1
        false => 0
    }
    return n
}
