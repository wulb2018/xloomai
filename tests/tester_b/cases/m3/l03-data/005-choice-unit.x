// case: 不带字段的选择分支
// stage: lower
// expect: ok
choice Shape {
    empty
    dot
}

fn f() -> Shape {
    return Shape.empty
}
