// case: 局部名字与接收者同名
// stage: names
// expect: error X0173 @ 9
record Point {
    x: F64
}

fn (p: Point) f() {
    const p = 1
    log("\{p}")
}
