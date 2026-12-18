// case: 语句前面有悬空的文档注释
// stage: syntax
// expect: error X0903 @ 5
fn f() -> I64 {
    /// 悬空
    return 1
}
