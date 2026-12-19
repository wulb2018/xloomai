// case: 十六进制字面量按期望的整数类型
// stage: types
// expect: ok
fn f() -> U8 {
    const n: U8 = 0xff
    return n
}
