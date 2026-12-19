// case: 带数据的分支没写括号
// stage: types
// expect: error X0311 @ 10
choice Shape {
    circle(radius: F64)
}

fn f(s: Shape) -> F64 {
    match s {
        circle => {
            return 1.0
        }
    }
}
