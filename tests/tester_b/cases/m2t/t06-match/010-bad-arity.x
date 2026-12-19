// case: 分支带的值个数不对
// stage: types
// expect: error X0311 @ 10
choice Shape {
    rect(w: F64, h: F64)
}

fn f(s: Shape) -> F64 {
    match s {
        rect(w) => {
            return w
        }
    }
}
