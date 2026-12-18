// case: 字符字面量不支持插值转义 \{
// stage: syntax
// expect: error X0003 @ 5
fn f() {
    const c = '\{'
}