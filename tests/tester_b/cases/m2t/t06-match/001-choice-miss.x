// case: 选择漏了分支
// stage: types
// expect: error X0310 @ 10
choice Shape {
    circle
    rect
}

fn f(s: Shape) -> I64 {
    match s {
        circle => {
            return 1
        }
    }
}
