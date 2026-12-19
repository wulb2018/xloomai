// case: 插值写出嵌套的 Result
// stage: lower
// expect: ok
fn f() {
    const x: Result[Option[I64], RangeErr] = ok(some(1))
    log("\{x}")
}
