// case: 循环里用问号
// stage: lower
// expect: ok
fn f(xs: List[Option[I64]]) -> Option[I64] {
    var n = 0
    for item in xs {
        set n = n + item?
    }
    return some(n)
}
