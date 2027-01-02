// case: T3 C1 Order 约束不满足（math.max 用在含 Map 的记录上）报错
// stage: types
// expect: error X0360 @ 14

use std.math

/// 不可排序记录（含 Map 字段）。
record Box {
    m: Map[String, I64]
}

/// math.max 需要 Order 约束。
fn bad_order() -> Box {
    return math.max(a: Box { m: Map.new() }, b: Box { m: Map.new() })
}
