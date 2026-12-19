// case: 空列表没有期望的类型
// stage: types
// expect: error X0323 @ 5
fn f() {
    const xs = []
    log("\{xs.len()}")
}
