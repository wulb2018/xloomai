// case: match 的分支可以是表达式
// stage: syntax
// expect: ok
fn f(shape: Shape) -> I64 {
    return match shape {
        circle(radius) => radius
        empty => 0
    }
}
