// case: 记录字面量可以写在一行里
// stage: syntax
// expect: ok
fn f() {
    const theme = Theme { color: 1, size: 2 }
    return theme
}
