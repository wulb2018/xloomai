// case: widen 能降级
// stage: lower
// expect: ok
fn f(n: U8) -> I64 {
    return widen(n)
}
