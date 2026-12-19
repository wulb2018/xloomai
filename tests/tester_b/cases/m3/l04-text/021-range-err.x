// case: 插值写出 RangeErr
// stage: lower
// expect: ok
fn f(n: I64) {
    match narrow[U8](n) {
        ok(v) => log("\{v}")
        err(e) => log("\{e}")
    }
}
