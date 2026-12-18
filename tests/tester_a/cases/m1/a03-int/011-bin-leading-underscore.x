// case: 0b 后面直接跟下划线报错 X0004
// stage: syntax
// expect: error X0004 @ 5
fn f() {
    const a = 0b_10
}
