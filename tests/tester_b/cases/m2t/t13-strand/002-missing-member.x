// case: 线没有实现接口的成员
// stage: types
// expect: error X0450 @ 16
/// 计数。
interface Counter @1 {
    /// 读。
    fn read() -> I64
}

/// 盒子。
strand Box @1 {
    /// 计数。
    give counter: Counter@1

    weave {
        provide counter = self
    }
}
