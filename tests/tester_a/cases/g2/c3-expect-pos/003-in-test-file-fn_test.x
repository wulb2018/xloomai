// case: 测试文件里的普通函数写 expect 同样报 X0027
// stage: syntax
// expect: error X0027 @ 5
fn helper() {
    expect true
}