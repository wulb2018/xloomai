// case: 超出范围的 Unicode 码点 \u{110000} 报错 X0003
// stage: syntax
// expect: error X0003 @ 5
fn f() {
    const s = "\u{110000}"
}