// case: 多行字符串没有比所在语句多缩进报错 X0012
// stage: syntax
// expect: error X0012 @ 6
fn f() {
    const s =
    \\not indented
}