// case: 多行字符串用在函数调用参数中
// stage: syntax
// expect: ok
fn call_mstr() {
    send(
        title: "hello",
        body:
            \\first line
            \\second line
    )
}