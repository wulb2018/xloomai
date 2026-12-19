// case: need 和 give 的版本号与声明一致
// stage: names
// expect: ok
/// 计数。
interface Count @1 {
    fn value() -> I64
}

/// 计数器。
strand Counter @1 {
    need source: Count@1

    /// 计数服务。
    give count: Count@1

    weave {
        provide count = self
    }
}
