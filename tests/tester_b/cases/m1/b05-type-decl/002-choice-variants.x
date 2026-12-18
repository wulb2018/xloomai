// case: 选择分支可以带参数，也可以不带
// stage: syntax
// expect: ok
choice Shape {
    circle(radius: F64)
    rect(w: F64, h: F64,)
    empty
}
