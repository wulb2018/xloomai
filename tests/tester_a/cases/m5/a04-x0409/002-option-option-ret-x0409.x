// case: 工具返回类型含 Option[Option[I64]] 报 X0409
// stage: types
// expect: error X0409 @ 7
/// 线。
strand S @1 {
    /// 工具。
    tool f() -> Option[Option[I64]] {
        return none
    }
}