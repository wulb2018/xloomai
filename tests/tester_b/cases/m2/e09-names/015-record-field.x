// case: 记录字面量的字段名不存在
// stage: names
// expect: error X0170 @ 10
record Point {
    x: F64
    y: F64
}

fn f() -> Point {
    return Point { x: 1.0, yy: 2.0 }
}
