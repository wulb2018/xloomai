// case: \u{} 空码点报错 X0003
// stage: syntax
// expect: error X0003 @ 5
fn f() {
    const s = "\u{}"
}