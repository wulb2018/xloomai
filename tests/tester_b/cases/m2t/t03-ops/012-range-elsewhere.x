// case: 范围不能写在 for 以外
// stage: types
// expect: error X0324 @ 5
fn f() {
    const r = 1..4
    log("\{r}")
}
