// case: 加减和乘除混用
// stage: syntax
// expect: error X0301 @ 5
fn f(a: I64, b: I64, c: I64) {
    const x = a + b * c
}
