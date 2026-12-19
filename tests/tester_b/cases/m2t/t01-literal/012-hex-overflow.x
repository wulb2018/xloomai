// case: 十六进制也要装得下
// stage: types
// expect: error X0321 @ 5
fn f() -> U8 {
    const n: U8 = 0x100
    return n
}
