// case: need 的键必须是 snake_case
// stage: syntax
// expect: error X0103 @ 6
/// 一条线。
strand Demo @1 {
    need BadKey: Dep@1
}
