// case: limit 为 0
// stage: types
// expect: error X0432 @ 5
fn f(xs: List[I64]) -> List[I64] {
    return together for x in xs limit 0 {
        x
    }
}
