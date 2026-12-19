// case: 无符号数不能取负
// stage: types
// expect: error X0322 @ 6
fn f() -> U8 {
    const n: U8 = 1
    return -n
}
