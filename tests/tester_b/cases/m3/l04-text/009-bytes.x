// case: 插值写出Bytes
// stage: lower
// expect: ok
fn f() {
    const x = "hi".bytes()
    log("\{x}")
}
