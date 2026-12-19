// case: none 没有期望的类型
// stage: types
// expect: error X0323 @ 5
fn f() {
    const n = none
    log("\{n}")
}
