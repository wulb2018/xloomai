// case: 范围可以写在 for 里
// stage: types
// expect: ok
fn f() -> I64 {
    var n = 0
    for i in 1..4 {
        set n = n + i
    }
    return n
}
