// case: 整数运算的工具算出确定结果
// stage: lower
// expect: ok
/// 整数运算。
strand Eval @1 {
    weave {
    }

    /// 加减乘除和括号。
    tool ints() -> I64 {
        return 1 + (2 * 3) - (4 / 2)
    }
}
