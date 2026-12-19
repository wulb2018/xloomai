// case: 只有没用到的局部名字时仍做类型检查
// stage: types
// expect: error X0174 @ 6
// expect: error X0321 @ 7
fn f() -> U8 {
    const spare = 1
    const n: U8 = 300
    return n
}
