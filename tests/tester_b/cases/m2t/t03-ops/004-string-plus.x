// case: 字符串不能用加号连接
// stage: types
// expect: error X0322 @ 5
fn f() -> String {
    return "a" + "b"
}
