// case: 列表的工具算出确定结果
// stage: lower
// expect: ok
/// 列表。
strand Eval @1 {
    weave {
    }

    /// push 与下标。
    tool list() -> I64 {
        var xs: List[I64] = [1, 2]
        xs.push(item: 3)
        return xs.len() + xs[0]
    }
}
