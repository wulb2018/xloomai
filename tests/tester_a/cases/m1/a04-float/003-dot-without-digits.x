// case: 小数点后没有数字（1.）不是合法浮点数
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    const a = 1.
}