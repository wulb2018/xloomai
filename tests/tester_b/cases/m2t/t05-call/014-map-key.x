// case: Map 的键要能哈希
// stage: types
// expect: error X0360 @ 5
fn f() -> I64 {
    const m: Map[F64, I64] = Map.new()
    return m.len()
}
