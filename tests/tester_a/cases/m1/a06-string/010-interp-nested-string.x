// case: 插值表达式中出现字符串字面量报错 X0006
// stage: syntax
// expect: error X0006 @ 5
fn f() {
    const s = "hi \{"inner"}"
}