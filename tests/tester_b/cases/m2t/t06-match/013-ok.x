// case: 分支写全就通过
// stage: types
// expect: ok
choice Shape {
    circle
    rect
}

fn f(s: Shape) -> I64 {
    match s {
        circle => {
            return 1
        }
        rect => {
            return 2
        }
    }
}
