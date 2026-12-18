// case: 字符串在行尾未关闭报错 X0002
// stage: syntax
// expect: error X0002 @ 5
fn f() {
    const s = "hello
}