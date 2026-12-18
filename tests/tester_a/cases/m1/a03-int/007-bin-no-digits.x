// case: 0b 后面没有二进制数字报错 X0004
// stage: syntax
// expect: error X0004 @ 5
fn f() {
    const a = 0b
}