// case: 无法识别的字符 & 报错 X0001
// stage: syntax
// expect: error X0001 @ 5
fn f(x: I64, y: I64) {
    const a = x & y
}