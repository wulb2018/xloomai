/// 盒子。
strand Box @1 {
    weave {
    }

    /// 读出这个点。
    tool read() -> Point {
        return Point { x: 1 }
    }
}
