// case: together 的结果不能整体写进插值
// stage: types
// expect: error X0322 @ 8
fn f() {
    const r = together {
        a: 1
    }
    log("\{r}")
}
