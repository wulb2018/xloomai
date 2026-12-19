// case: 方法能降级
// stage: lower
// expect: ok
record Point {
    x: I64
    y: I64
}

fn (p: Point) sum() -> I64 {
    return p.x + p.y
}

fn f() -> I64 {
    const p = Point { x: 1, y: 2 }
    return p.sum()
}
