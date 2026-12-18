// case: 指数符号后没有数字报错 X0004
// stage: syntax
// expect: error X0004 @ 5
fn f() {
    const a = 1.5e+
}