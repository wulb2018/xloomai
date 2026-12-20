// case: 泛型函数的工具算出确定结果
// stage: lower
// expect: ok
fn id[T](x: T) -> T {
    return x
}

/// 泛型。
strand Eval @1 {
    weave {
    }

    /// 按 I64 调用泛型函数。
    tool generic() -> I64 {
        return id(x: 11)
    }
}
