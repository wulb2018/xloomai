// case: 二进制整数末尾带下划线报错 X0004
// stage: syntax
// expect: error X0004 @ 5
fn f() {
    const a = 0b10_
}