// case: 返回记录
// stage: lower
// expect: ok
record Point {
    x: I64
    y: I64
}

fn f() -> Point {
    return Point { x: 1, y: 2 }
}
