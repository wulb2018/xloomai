// case: Option Result 和问号的工具算出确定结果
// stage: lower
// expect: ok
fn take(x: Option[I64]) -> Option[I64] {
    const v = x?
    return some(v)
}

fn small(n: I64) -> Result[I64, RangeErr] {
    return ok(n)
}

/// Option 与 Result。
strand Eval @1 {
    weave {
    }

    /// 问号取出 Option。
    tool opt() -> I64 {
        const n = take(x: some(8)) else {
            return 0
        }
        return n
    }

    /// 问号取出 Result。
    tool res() -> I64 {
        const n = small(n: 6) else {
            return 0
        }
        return n
    }
}
