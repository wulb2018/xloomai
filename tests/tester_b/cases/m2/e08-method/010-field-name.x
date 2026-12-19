// case: 方法名与记录字段同名
// stage: names
// expect: error X0141 @ 8
record Point {
    x: F64
}

fn (p: Point) x() -> F64 {
    return 0.0
}
