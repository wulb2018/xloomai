// case: 超出 I64 的整数字面量
// stage: types
// expect: error X0321 @ 5
fn f() -> I64 {
    const n: I64 = 9223372036854775808
    return n
}
