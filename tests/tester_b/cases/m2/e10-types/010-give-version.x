// case: give 的版本号与声明不符
// stage: names
// expect: error X0176 @ 12
/// 计数。
interface Count @1 {
    fn value() -> I64
}

/// 计数器。
strand Counter @1 {
    /// 计数服务。
    give count: Count@2
}
