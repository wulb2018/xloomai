// case: 线实现了接口的每个成员
// stage: types
// expect: ok
/// 计数。
interface Counter @1 {
    /// 读。
    fn read() -> I64
}

/// 盒子。
strand Box @1 {
    /// 计数。
    give counter: Counter@1

    var n: I64 = 0

    weave {
        provide counter = self
    }

    fn read() -> I64 {
        return n
    }
}
