// case: 多行字符串
// stage: lower
// expect: ok
fn f() -> String {
    const s =
        \\SELECT name
        \\FROM users
    return s
}
