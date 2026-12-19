// case: 插值写出Option
// stage: lower
// expect: ok
fn f() {
    const x: Option[I64] = some(5)
    log("\{x}")
}
