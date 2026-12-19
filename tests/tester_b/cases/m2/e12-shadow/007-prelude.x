// case: 局部名字与预置值同名
// stage: names
// expect: error X0173 @ 5
fn f() {
    const log = 1
    fail("\{log}")
}
