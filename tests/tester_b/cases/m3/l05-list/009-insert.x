// case: List.insert 还不支持降级
// stage: lower
// expect: error X1101 @ 6
fn f() {
    var xs: List[I64] = [1]
    xs.insert(index: 0, item: 2)
    log("\{xs.len()}")
}
