// case: 文档注释 /// 写在左大括号后面报错 X0007
// stage: syntax
// expect: error X0007 @ 4
fn f() { /// 不能写在行尾
    const a = 1
}