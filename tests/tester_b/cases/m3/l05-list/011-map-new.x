// case: Map 还不支持降级
// stage: lower
// expect: error X1101 @ 5
fn f() -> I64 {
    const m: Map[String, I64] = Map.new()
    return m.len()
}
