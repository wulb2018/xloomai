// case: 循环里提前 return
// stage: lower
// expect: ok
fn f(xs: List[I64]) -> I64 {
    for x in xs {
        if x > 0 {
            return x
        }
    }
    return 0
}
