// case: 没有这个方法
// stage: types
// expect: error X0330 @ 10
record Point {
    x: I64
}

fn f() -> I64 {
    const p = Point { x: 1 }
    return p.nope()
}
