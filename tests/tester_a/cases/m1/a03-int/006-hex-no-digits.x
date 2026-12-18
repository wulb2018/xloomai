// case: 0x 后面没有十六进制数字报错 X0004
// stage: syntax
// expect: error X0004 @ 5
fn f() {
    const a = 0x
}