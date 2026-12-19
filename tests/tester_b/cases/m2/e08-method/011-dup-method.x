// case: 同一个类型上方法重名
// stage: names
// expect: error X0172 @ 12
record Point {
    x: F64
}

fn (p: Point) norm() -> F64 {
    return p.x
}

fn (p: Point) norm() -> F64 {
    return 0.0
}
