// case: 相等比较不能连写
// stage: syntax
// expect: error X0302 @ 5
fn f(a: I64, b: I64, c: I64) {
    const x = a == b == c
}
