// case: 多行记录字面量可以写末尾逗号
// stage: syntax
// expect: ok
fn f() {
    const theme = Theme {
        color: 1,
        size: 2,
    }
    return theme
}
