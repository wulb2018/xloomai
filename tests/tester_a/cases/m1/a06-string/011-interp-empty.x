// case: 空插值 \{} 报错 X0006
// stage: syntax
// expect: error X0006 @ 5
fn f() {
    const s = "hi \{}"
}