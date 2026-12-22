// case: List.insert 降级成功
// stage: lower
// expect: ok
fn f() {
    var xs: List[I64] = [1]
    xs.insert(index: 0, item: 2)
    log("\{xs.len()}")
}
