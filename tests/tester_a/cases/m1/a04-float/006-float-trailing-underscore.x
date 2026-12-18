// case: 浮点数小数部分末尾带下划线报错 X0004
// stage: syntax
// expect: error X0004 @ 5
fn f() {
    const a = 1.5_
}