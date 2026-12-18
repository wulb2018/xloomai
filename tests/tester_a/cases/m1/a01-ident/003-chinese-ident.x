// case: 标识符中出现中文字符报错 X0001
// stage: syntax
// expect: error X0001 @ 5
fn f() {
    const 变量 = 1
}