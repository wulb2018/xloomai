// case: Map.insert 降级成功
// stage: lower
// expect: ok
fn f() {
    var m: Map[String, I64] = Map.new()
    m.insert(key: "a", value: 1)
    log("\{m.len()}")
}
