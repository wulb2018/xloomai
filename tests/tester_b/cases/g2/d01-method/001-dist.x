// case: 带接收者的方法可以返回距离
// stage: syntax
// expect: ok
fn (p: Point) dist(to: Point) -> F64 {
    return p.x - to.x
}
