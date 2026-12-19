// case: 负数不能给 U8
// stage: types
// expect: error X0321 @ 5
fn f() -> U8 {
    const n: U8 = -1
    return n
}
