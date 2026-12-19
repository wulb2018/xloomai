// case: 插值写出Result
// stage: lower
// expect: ok
fn f() {
    const x: Result[I64, RangeErr] = ok(1)
    log("\{x}")
}
