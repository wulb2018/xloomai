// case: U8 可以 widen 到 F32
// stage: types
// expect: ok
fn f(n: U8) -> F32 {
    return widen(n)
}
