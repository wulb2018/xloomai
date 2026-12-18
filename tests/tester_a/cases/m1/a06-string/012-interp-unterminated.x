// case: 未关闭的插值报错 X0006
// stage: syntax
// expect: error X0006 @ 5
fn f(x: I64) {
    const s = "hi \{x"
}