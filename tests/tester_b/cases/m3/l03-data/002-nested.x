// case: 嵌套的记录
// stage: lower
// expect: ok
record Point {
    x: I64
}

record Line {
    a: Point
    b: Point
}

fn f() -> I64 {
    const line = Line { a: Point { x: 1 }, b: Point { x: 2 } }
    return line.a.x + line.b.x
}
