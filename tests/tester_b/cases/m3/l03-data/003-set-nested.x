// case: set 嵌套记录的字段
// stage: lower
// expect: ok
record Point {
    x: I64
}

record Line {
    a: Point
}

fn f() -> I64 {
    var line = Line { a: Point { x: 1 } }
    set line.a.x = 9
    return line.a.x
}
