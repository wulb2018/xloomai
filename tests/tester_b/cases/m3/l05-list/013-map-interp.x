// case: Map 写进插值还不支持降级
// stage: lower
// expect: error X1101 @ 5
fn f() {
    const m: Map[String, I64] = Map.new()
    log("\{m}")
}
