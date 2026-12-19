// case: 模块名以数字开头时，工具签名里的记录仍能写出合法类型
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
