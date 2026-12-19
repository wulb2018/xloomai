// case: while 循环
// stage: lower
// expect: ok
fn f() -> I64 {
    var n = 0
    while n < 3 {
        set n = n + 1
    }
    return n
}
