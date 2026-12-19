// case: limit 不是整数
// stage: types
// expect: error X0320 @ 5
fn f(xs: List[I64]) -> List[I64] {
    return together for x in xs limit "a" {
        x
    }
}
