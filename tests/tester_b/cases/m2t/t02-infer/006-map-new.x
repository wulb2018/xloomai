// case: Map.new 没有期望的类型
// stage: types
// expect: error X0323 @ 5
fn f() {
    const m = Map.new()
    log("\{m.len()}")
}
