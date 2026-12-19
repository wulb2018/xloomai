// case: provide 右边不是 self
// stage: types
// expect: error X0450 @ 17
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
        const other = 1
        provide counter = other
        log("\{other}")
    }

    fn read() -> I64 {
        return 0
    }
}
