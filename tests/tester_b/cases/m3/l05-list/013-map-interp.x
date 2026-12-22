// case: Map 写进插值降级成功
// stage: lower
// expect: ok
fn f() {
    const m: Map[String, I64] = Map.new()
    log("\{m}")
}
