// case: 指数 e 后面没有数字报错 X0004
// stage: syntax
// expect: error X0004 @ 5
fn f() {
    const a = 1e
}