// case: 记录可以比较相等
// stage: lower
// expect: ok
record Point {
    x: I64
    y: I64
}

fn f() -> Bool {
    const a = Point { x: 1, y: 2 }
    const b = Point { x: 1, y: 2 }
    return a == b
}
