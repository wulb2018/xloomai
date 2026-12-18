// case: 数字和单位之间有空格不构成量，报语法错误 X0020
// stage: syntax
// expect: error X0020 @ 5
fn f() {
    const a = 5 ms
}