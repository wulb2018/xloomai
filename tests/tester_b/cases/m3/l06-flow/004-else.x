// case: else 块
// stage: lower
// expect: ok
fn f(xs: List[I64]) -> I64 {
    const n = xs.first() else {
        return 0
    }
    return n
}
