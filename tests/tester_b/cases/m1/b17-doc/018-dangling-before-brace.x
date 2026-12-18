// case: 块的右括号前有悬空的文档注释
// stage: syntax
// expect: error X0903 @ 5
fn f() {
    /// 悬空
}
