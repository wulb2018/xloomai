// case: 空字符字面量 '' 报错 X0002
// stage: syntax
// expect: error X0002 @ 5
fn f() {
    const c = ''
}