// case: give 缺少文档
// stage: syntax
// expect: error X0901 @ 6
/// 一条线。
strand Demo @1 {
    give count: Count@1
}
