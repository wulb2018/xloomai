// case: 合法的 ASCII 标识符（字母、数字、下划线）
// stage: syntax
// expect: ok
record Point2D {
    x_pos: I64
    y_pos: I64
}

fn valid_idents_1(a: I64, b_2: I64) -> I64 {
    const foo_bar_2 = a + b_2
    return foo_bar_2
}
