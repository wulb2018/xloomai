// case: 类型上的函数能降级
// stage: lower
// expect: ok
record Point {
    x: I64
}

fn Point.origin() -> Point {
    return Point { x: 0 }
}

fn f() -> I64 {
    return Point.origin().x
}
