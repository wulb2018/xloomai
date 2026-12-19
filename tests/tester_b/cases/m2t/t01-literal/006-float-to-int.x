// case: 小数字面量不能给整数
// stage: types
// expect: error X0321 @ 5
fn f() -> I64 {
    const n: I64 = 2.5
    return n
}
