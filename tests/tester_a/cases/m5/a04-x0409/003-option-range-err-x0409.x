// case: 工具参数含 Option[RangeErr] 报 X0409
// stage: types
// expect: error X0409 @ 7
/// 线。
strand S @1 {
    /// 工具。
    tool f(x: Option[RangeErr]) {
        log("\{x}")
    }
}