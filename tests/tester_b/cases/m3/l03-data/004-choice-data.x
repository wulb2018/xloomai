// case: 带字段的选择分支
// stage: lower
// expect: ok
choice Shape {
    circle(radius: F64)
    rect(w: F64, h: F64)
}

fn f() -> Shape {
    return Shape.rect(w: 2.0, h: 3.0)
}
