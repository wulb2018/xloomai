// case: 语句中间出现制表符报错 X0010
// stage: syntax
// expect: error X0010 @ 5
fn f() {
    const	a = 1
}
