// case: 009-layout-outside-paren-bad
// stage: types
// expect: error X0012 @ 14

/// 坐标。
record Point {
    x: I64
    y: I64
}

fn bad_outside() -> Point {
    const p = Point {
        x: 1,
        }
    return p
}
