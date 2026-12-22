// case: Map.new 降级成功
// stage: lower
// expect: ok
fn f() -> I64 {
    const m: Map[String, I64] = Map.new()
    return m.len()
}
