// case: 记录字面量缺字段
// stage: types
// expect: error X0204 @ 10
record Point {
    x: I64
    y: I64
}

fn f() -> Point {
    return Point { x: 1 }
}
