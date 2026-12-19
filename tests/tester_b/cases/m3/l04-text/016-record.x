// case: 插值写出记录
// stage: lower
// expect: ok
record Point {
    x: I64
    y: I64
}

fn f() {
    const p = Point { x: 1, y: 2 }
    log("\{p}")
}
