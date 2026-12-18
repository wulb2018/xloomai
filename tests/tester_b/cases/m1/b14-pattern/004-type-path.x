// case: 模式可以带类型路径
// stage: syntax
// expect: ok
fn f(shape: Shape) -> I64 {
    return match shape {
        Shape.circle(r) => r
        Shape.empty => 0
    }
}
