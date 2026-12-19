// case: 不同宽度的整数不能直接相加
// stage: types
// expect: error X0322 @ 7
fn f() -> I64 {
    const a: I32 = 1
    const b: I64 = 2
    return a + b
}
