/// 什么也不做：量启动要多久。
strand Bench @1 {
    /// 原样返回。
    /// n: 任意的数
    tool run(n: I64) -> String {
        return "\{n}"
    }
}
