// case: 选择可以比较相等
// stage: lower
// expect: ok
choice Shape {
    empty
    dot(n: I64)
}

fn f() -> Bool {
    return Shape.dot(n: 1) == Shape.dot(n: 1)
}
