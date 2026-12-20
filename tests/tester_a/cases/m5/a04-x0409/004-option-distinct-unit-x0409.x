// case: 工具参数含 Option[底层为 Unit 的区分类型] 报 X0409
// stage: types
// expect: error X0409 @ 9
distinct Marker = Unit

/// 线。
strand S @1 {
    /// 工具。
    tool f(x: Option[Marker]) {
        log("\{x}")
    }
}