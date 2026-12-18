// case: 圆括号和方括号内可以随意换行
// stage: syntax
// expect: ok
fn wrapped(
    a: I64,
    b: I64,
) -> List[
    I64
] {
    const xs = [
        a,
        b,
    ]
    const y = (
        a
        + b
    )
    return xs
}