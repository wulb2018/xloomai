// case: 工具签名用到的记录出现在线单元的类型表里
// stage: lower
// expect: ok
record Point {
    x: I64
}

/// 盒子。
strand Box @1 {
    weave {
    }

    /// 读出这个点。
    tool read() -> Point {
        return Point { x: 1 }
    }
}
