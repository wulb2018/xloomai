// case: 工具缺少文档
// stage: syntax
// expect: error X0901 @ 6
/// 一条线。
strand Demo @1 {
    tool current() -> I64 {
        return 1
    }
}
