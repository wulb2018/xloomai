// case: 插值写出Unit
// stage: lower
// expect: ok
fn f() {
    const x = log("u")
    log("\{x}")
}
