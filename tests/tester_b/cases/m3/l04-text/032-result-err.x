// case: 插值写出 err
// stage: lower
// expect: ok
fn f(n: I64) {
    const x = narrow[U8](n)
    log("\{x}")
}
