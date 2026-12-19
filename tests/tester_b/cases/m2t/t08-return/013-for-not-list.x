// case: for 右边必须是列表或范围
// stage: types
// expect: error X0320 @ 5
fn f() {
    for x in 1 {
        log("\{x}")
    }
}
