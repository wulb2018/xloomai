// case: 记录字面量和读字段
// stage: lower
// expect: ok
record Point {
    x: I64
    y: I64
}

fn f() -> I64 {
    const p = Point { x: 3, y: 4 }
    return p.x + p.y
}
