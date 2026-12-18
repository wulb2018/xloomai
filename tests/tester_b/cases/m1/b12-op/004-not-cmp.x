// case: not 直接放在比较前面
// stage: syntax
// expect: error X0301 @ 5
fn f(a: I64, b: I64) {
    const x = not a == b
}
