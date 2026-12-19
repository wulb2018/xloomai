fn helper() -> I64 {
    return 1
}

record Point {
    x: I64
}

fn Point.origin() -> Point {
    return Point { x: 0 }
}

const limit = 2
