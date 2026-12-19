// case: for 走列表
// stage: lower
// expect: ok
fn f() -> I64 {
    const xs: List[I64] = [1, 2, 3]
    var n = 0
    for x in xs {
        set n = n + x
    }
    return n
}
