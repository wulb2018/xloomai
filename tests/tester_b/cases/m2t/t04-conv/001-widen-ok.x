// case: widen 把 U8 放到 I64
// stage: types
// expect: ok
fn f(n: U8) -> I64 {
    return widen(n)
}
