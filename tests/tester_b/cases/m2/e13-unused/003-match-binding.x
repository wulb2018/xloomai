// case: 匹配里的绑定没用到
// stage: names
// expect: error X0174 @ 11
choice Shape {
    circle(radius: F64)
    empty
}

fn f(s: Shape) {
    match s {
        circle(radius) => log("圆")
        empty => log("空")
    }
}
