// case: 字符串和注释中的制表符不报错
// stage: syntax
// expect: ok
fn f() {
    // 注释里的	制表符
    const s = "字符串里的	制表符"
}
