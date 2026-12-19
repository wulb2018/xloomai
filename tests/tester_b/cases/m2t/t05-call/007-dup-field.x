// case: 记录字段写了两次
// stage: types
// expect: error X0204 @ 9
record Point {
    x: I64
}

fn f() -> Point {
    return Point { x: 1, x: 2 }
}
