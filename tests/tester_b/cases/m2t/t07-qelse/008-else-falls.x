// case: else 块走到了结尾
// stage: types
// expect: error X0341 @ 5
fn f(o: Option[I64]) -> I64 {
    const n = o else {
        log("空")
    }
    return n
}
