// case: 类型.类型上的函数能找到
// stage: names
// expect: ok
record Point {
    x: F64
    y: F64
}

fn Point.origin() -> Point {
    return Point { x: 0.0, y: 0.0 }
}

fn f() -> Point {
    return Point.origin()
}
