// case: 会丢信息的方向不能 widen
// stage: types
// expect: error X0130 @ 5
fn f(n: I64) -> U8 {
    return widen(n)
}
