// case: 003-refinement-errors
// stage: types
// expect: error X0492 @ 34
// expect: error X0492 @ 36
// expect: error X0492 @ 36
// expect: error X0492 @ 38
// expect: error X0492 @ 38
// expect: error X0492 @ 38

/// 含限制字段的记录。
pub record BadRec {
    /// 受限字段。
    v: U8 in 0..=9
}

/// 间接引用受限记录。
pub record OuterRec {
    /// 内层。
    inner: BadRec
}

/// 含限制分支的选择。
pub choice BadChoice {
    /// 分支。
    one(s: String len 1..=5)
}

/// 含限制底层类型的区分类型。
pub distinct Small = U8 in 1..=3

/// remote 接口中非最外层限制全部报 X0492。
pub interface BadRef @1 remote {
    /// 结果上有限制。
    fn ret_ref() -> U8 in 1..=9
    /// 泛型参数里有限制，多个参数各报一条。
    fn nested_args(a: List[U8 in 0..=9], b: Option[String len 1..=4]) -> Unit
    /// 记录、选择、区分类型里的限制（含间接）。
    fn indirect(r: OuterRec, c: BadChoice, d: Small) -> Unit
}

/// 非 remote 接口不报 X0492。
pub interface LocalRef @1 {
    /// 允许。
    fn ok_here(a: List[U8 in 0..=9], r: OuterRec) -> U8 in 1..=9
}
