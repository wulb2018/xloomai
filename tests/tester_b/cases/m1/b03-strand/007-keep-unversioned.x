// case: keep 的类型可以不写版本
// stage: syntax
// expect: ok
/// 一条线。
strand Demo @1 {
    keep n: I64 = 0
}
