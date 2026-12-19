// case: if 里提前 return
// stage: lower
// expect: ok
fn f(n: I64) -> I64 {
    if n < 0 {
        return 0
    }
    return n
}
