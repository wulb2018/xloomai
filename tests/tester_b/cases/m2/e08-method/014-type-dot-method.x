// case: 用类型.方法名去找方法
// stage: names
// expect: error X0170 @ 14
record Point {
    x: F64
    y: F64
}

fn (p: Point) dist(to: Point) -> F64 {
    return p.x + to.x
}

fn use_it() {
    const d = Point.dist
    log("\{d}")
}
