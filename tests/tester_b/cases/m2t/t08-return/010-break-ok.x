// case: 循环里可以 break
// stage: types
// expect: ok
fn f() -> I64 {
    var n = 0
    for i in 0..3 {
        set n = i
        break
    }
    return n
}
