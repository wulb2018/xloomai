// case: T3 C2 native 用作普通函数名
// stage: types
// expect: ok

/// 用作函数名。
fn native(x: I64) -> I64 {
    return x + 1
}

/// 调用名为 native 的函数。
fn caller() -> I64 {
    return native(41)
}
