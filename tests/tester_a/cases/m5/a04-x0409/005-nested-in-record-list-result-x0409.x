// case: 不可编码为 JSON 的类型藏在记录/列表里作为工具参数报 X0409
// stage: types
// expect: error X0409 @ 11
record BadRec {
    nested: Option[Option[String]]
}

/// 线。
strand S @1 {
    /// 工具。
    tool f(xs: List[BadRec]) {
        log("\{xs.len()}")
    }
}