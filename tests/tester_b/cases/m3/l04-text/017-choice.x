// case: 插值写出选择的分支
// stage: lower
// expect: ok
choice Shape {
    circle(radius: F64)
    empty
}

fn f() {
    const a = Shape.circle(radius: 2.0)
    const b = Shape.empty
    log("\{a}")
    log("\{b}")
}
