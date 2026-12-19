// case: else 用在一定有值的值上
// stage: types
// expect: error X0351 @ 5
fn f() -> I64 {
    const n = 1 else {
        return 0
    }
    return n
}
