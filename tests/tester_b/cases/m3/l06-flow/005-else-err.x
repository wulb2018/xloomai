// case: else 带上错误
// stage: lower
// expect: ok
fn f(n: I64) -> I64 {
    const small = narrow[U8](n) else |e| {
        log("\{e}")
        return 0
    }
    return widen(small)
}
