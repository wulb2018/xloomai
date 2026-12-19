// case: 超过 U8 的整数字面量
// stage: types
// expect: error X0321 @ 5
fn f() -> U8 {
    const n: U8 = 300
    return n
}
