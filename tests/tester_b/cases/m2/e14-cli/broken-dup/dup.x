// expect: error X0173 @ 5
// expect: error X0174 @ 4
fn f() {
    const a = 1
    const a = 1
    log("\{a}")
}
