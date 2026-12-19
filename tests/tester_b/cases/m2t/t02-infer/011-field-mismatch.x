// case: 字段值的类型不符
// stage: types
// expect: error X0320 @ 9
record Point {
    x: I64
}

fn f() -> Point {
    return Point { x: "a" }
}
