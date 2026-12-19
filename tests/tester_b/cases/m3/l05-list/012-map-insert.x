// case: Map 的方法还不支持降级
// stage: lower
// expect: error X1101 @ 5
fn f() {
    var m: Map[String, I64] = Map.new()
    m.insert(key: "a", value: 1)
    log("\{m.len()}")
}
