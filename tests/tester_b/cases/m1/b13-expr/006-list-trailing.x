// case: 列表可以写末尾逗号
// stage: syntax
// expect: ok
fn f() {
    const items = [1, 2,]
    return items
}
