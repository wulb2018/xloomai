// case: 记录字面量可以没有字段
// stage: syntax
// expect: ok
fn f() {
    const theme = Theme {}
    return theme
}
