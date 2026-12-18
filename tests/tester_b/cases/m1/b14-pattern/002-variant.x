// case: 模式可以是分支名，参数可有可无
// stage: syntax
// expect: ok
fn f(shape: Shape) -> I64 {
    return match shape {
        empty => 0
        circle(radius) => radius
    }
}
