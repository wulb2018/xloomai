// case: 类型名 UpperCamel，值名 snake_case
// stage: syntax
// expect: ok
/// 一对值。
pub record Pair[T, U] {
    left: T
    right: U
}

/// 两条分支。
pub choice Outcome {
    not_found(path: String)
    empty
}

distinct UserId = U64

/// 一条线。
strand NameOk @1 {
    need audit_log: Audit@1
    /// 对外的键。
    give brightener: Brightener@1
    const max_hits = 1
    var hit_count: I64 = 0
}

fn load_config(file_name: String) -> I64 {
    const doubled = |item| item
    return doubled
}

/// 取较大的那个。
pub fn largest[T: Order](items: List[T]) -> I64 {
    return 1
}
