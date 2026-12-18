// case: 缩进过浅（嵌套块内仅 4 空格而非 8 空格）报错 X0012
// stage: syntax
// expect: error X0012 @ 6
fn f(x: Bool) {
    if x {
    const a = 1
    }
}