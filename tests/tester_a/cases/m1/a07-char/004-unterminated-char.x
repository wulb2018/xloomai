// case: 未结束的字符字面量报错 X0002
// stage: syntax
// expect: error X0002 @ 5
fn f() {
    const c = 'a
}