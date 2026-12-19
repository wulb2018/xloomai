// case: Option 的 else 不能写错误名
// stage: types
// expect: error X0351 @ 6
fn f() -> I64 {
    const o: Option[I64] = some(1)
    const n = o else |e| {
        log("\{e}")
        return 0
    }
    return n
}
