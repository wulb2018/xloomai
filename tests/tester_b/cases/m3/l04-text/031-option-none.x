// case: 插值写出 none
// stage: lower
// expect: ok
fn f() {
    const x: Option[I64] = none
    log("\{x}")
}
