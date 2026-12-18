// case: \u 后面没有 { 报错 X0003
// stage: syntax
// expect: error X0003 @ 5
fn f() {
    const s = "\u41"
}