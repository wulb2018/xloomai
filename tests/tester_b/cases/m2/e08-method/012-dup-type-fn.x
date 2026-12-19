// case: 同一个类型上的函数重名
// stage: names
// expect: error X0172 @ 13
record Point {
    x: F64
    y: F64
}

fn Point.origin() -> Point {
    return Point { x: 0.0, y: 0.0 }
}

fn Point.origin() -> Point {
    return Point { x: 1.0, y: 1.0 }
}
