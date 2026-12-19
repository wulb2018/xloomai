// case: 循环里 match
// stage: lower
// expect: ok
fn f(xs: List[Option[I64]]) -> I64 {
    var n = 0
    for item in xs {
        match item {
            some(v) => {
                set n = n + v
            }
            none => {}
        }
    }
    return n
}
