// case: 本模块记录上的方法和类型上的函数都能解析
// stage: names
// expect: ok
record Point {
    x: F64
    y: F64
}

fn Point.origin() -> Point {
    return Point { x: 0.0, y: 0.0 }
}

fn (p: Point) dist(to: Point) -> F64 {
    return p.x + to.x
}

fn use_them() -> F64 {
    const a = Point.origin()
    const b = Point { x: 3.0, y: 4.0 }
    return a.dist(to: b)
}
