// case: 局部名字与参数同名
// stage: names
// expect: error X0173 @ 5
fn f(count: I64) {
    const count = 1
    log("\{count}")
}
