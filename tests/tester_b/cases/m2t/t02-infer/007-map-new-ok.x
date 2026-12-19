// case: Map.new 跟着期望的 Map
// stage: types
// expect: ok
fn f() -> Map[String, I64] {
    return Map.new()
}
