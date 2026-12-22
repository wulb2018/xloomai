// case: 008-layout-record-and-within-comma
// stage: types
// expect: ok

/// 坐标。
record Point {
    /// x。
    x: I64
    /// y。
    y: I64
}

/// 包裹。
record Boxed {
    /// 值。
    v: Result[I64, OverBudget]
    /// 计数。
    n: I64
}

fn take(p: Point) -> I64 {
    return p.x + p.y
}

fn calc(a: Result[I64, OverBudget]) -> I64 {
    const v = a else {
        return 0
    }
    return v
}

fn expensive() -> I64 uses pay {
    return 1
}

/// 括号内折开记录与 within 末尾逗号。
fn layout_ok() -> I64 uses pay {
    const r = take(
        p: Point {
            x: 1,
            y: 2,
        },
    )
    const p1 = calc(a: pay expensive() within 1s,)
    const xs = [pay expensive() within 1s,]
    const bx = Boxed {
        v: pay expensive() within 1s,
        n: 2,
    }
    return r + p1 + xs.len() + bx.n
}
