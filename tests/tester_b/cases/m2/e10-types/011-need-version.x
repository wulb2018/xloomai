// case: need 的版本号与声明不符
// stage: names
// expect: error X0176 @ 11
/// 计数。
interface Count @1 {
    fn value() -> I64
}

/// 计数器。
strand Counter @1 {
    need source: Count@2
}
