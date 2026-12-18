// case: 文档注释 /// 写在语句行尾报错 X0007
// stage: syntax
// expect: error X0007 @ 5
fn f() {
    const a = 1 /// 不能写在行尾
}