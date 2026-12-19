// case: widen 没有目标类型
// stage: types
// expect: error X0323 @ 5
fn f(n: U8) {
    const x = widen(n)
    log("\{x}")
}
