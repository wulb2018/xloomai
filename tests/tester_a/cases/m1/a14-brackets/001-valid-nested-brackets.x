// case: 合法的嵌套圆括号、方括号与大括号
// stage: syntax
// expect: ok
fn f(xs: List[I64]) -> I64 {
    const v = (xs[0] + 1)
    return v
}