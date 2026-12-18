// case: 无法识别的字符反引号报错 X0001
// stage: syntax
// expect: error X0001 @ 5
fn f() {
    const a = `x`
}