// case: 无效 Unicode 代理项码点 \u{D800} 报错 X0003
// stage: syntax
// expect: error X0003 @ 5
fn f() {
    const s = "\u{D800}"
}