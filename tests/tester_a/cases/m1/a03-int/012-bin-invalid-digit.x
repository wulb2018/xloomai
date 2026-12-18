// case: 二进制整数出现非 0/1 数字报错 X0004
// stage: syntax
// expect: error X0004 @ 5
fn f() {
    const a = 0b102
}
