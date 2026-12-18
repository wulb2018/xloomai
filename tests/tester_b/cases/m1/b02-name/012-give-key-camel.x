// case: give 的键必须是 snake_case
// stage: syntax
// expect: error X0103 @ 7
/// 一条线。
strand Demo @1 {
    /// 对外提供。
    give BadKey: Dep@1
}
