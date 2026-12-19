// case: match 当值时各分支类型要一致
// stage: types
// expect: error X0320 @ 7
fn f(b: Bool) -> I64 {
    const n = match b {
        true => 1
        false => "no"
    }
    return n
}
