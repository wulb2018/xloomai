// case: for 走闭区间
// stage: lower
// expect: ok
fn f() -> I64 {
    var n = 0
    for i in 1..=3 {
        set n = n + i
    }
    return n
}
