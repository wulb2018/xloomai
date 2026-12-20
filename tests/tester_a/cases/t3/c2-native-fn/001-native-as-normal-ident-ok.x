// case: T3 C2 native 在普通位置仍是合法标识符
// stage: types
// expect: ok

/// 用作参数名。
fn with_param(native: I64) -> I64 {
    return native + 1
}

/// 用作常量名。
fn with_const() -> I64 {
    const native = 41
    return with_param(native)
}
