// case: 十六进制整数不能带单位后缀
// stage: syntax
// expect: error X0005 @ 5
fn f() {
    const a = 0x10ms
}