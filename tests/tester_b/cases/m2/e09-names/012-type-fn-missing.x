// case: 类型上没有这个函数
// stage: names
// expect: error X0170 @ 14
record Point {
    x: F64
    y: F64
}

fn Point.origin() -> Point {
    return Point { x: 0.0, y: 0.0 }
}

fn f() {
    const p = Point.originn()
    log("\{p}")
}
