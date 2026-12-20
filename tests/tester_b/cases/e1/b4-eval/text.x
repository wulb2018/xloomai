// case: 字符串插值后的长度
// stage: lower
// expect: ok
/// 文本。
strand Eval @1 {
    weave {
    }

    /// 插值后再取长度。
    tool text() -> I64 {
        const s = "n=\{1 + 2}"
        return s.len()
    }
}
