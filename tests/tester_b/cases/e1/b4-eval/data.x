// case: 记录和选择的工具算出确定结果
// stage: lower
// expect: ok
record Point {
    x: I64
    y: I64
}

choice Flag {
    on
    off
}

/// 记录和选择。
strand Eval @1 {
    weave {
    }

    /// 读记录字段并匹配选择。
    tool data() -> I64 {
        const p = Point { x: 4, y: 5 }
        const f = Flag.on
        match f {
            on => {
                return p.x + p.y
            }
            off => {
                return 0
            }
        }
    }
}
