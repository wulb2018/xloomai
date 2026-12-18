// case: 记录字面量的类型可以带模块路径
// stage: syntax
// expect: ok
fn f() {
    const theme = ui.Theme { color: 1 }
    return theme
}
