// case: 局部名字与外层块的局部名字同名
// stage: names
// expect: error X0173 @ 8
fn f() {
    const n = 1
    log("\{n}")
    if true {
        const n = 2
        log("\{n}")
    }
}
