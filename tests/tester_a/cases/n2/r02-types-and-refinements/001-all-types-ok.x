// case: 001-all-types-ok
// stage: types
// expect: ok

/// 区分类型。
pub distinct UserId = I64

/// 泛型记录。
pub record Pair[A, B] {
    /// 左。
    first: A
    /// 右。
    second: B
}

/// 经 List 自引用记录。
pub record Tree {
    /// 标签。
    label: String
    /// 子节点。
    children: List[Tree]
}

/// 带数据选择。
pub choice ErrA {
    /// 无数据。
    empty
    /// 带原因。
    detail(msg: String, code: U16)
}

/// 另一错误。
pub record ErrB {
    /// 码。
    n: I32
}

/// 涵盖全部允许的跨机器类型与参数最外层限制。
pub interface Full @1 remote {
    /// 各种标量与复合类型。
    fn echo(
        a: I8,
        b: U8 in 1..=9,
        c: I16,
        d: U32,
        e: I64,
        f: U64,
        g: F32,
        h: F64,
        flag: Bool,
        ch: Char,
        s: String len 1..=9,
        bs: Bytes,
        dur: Duration,
        tok: Tokens,
        xs: List[I64] len 0..=9,
        mp: Map[String, I64],
        nested_opt: Option[Option[I64]],
        uid: UserId,
        pr: Pair[String, Bool],
        tree: Tree,
    ) -> Result[Tree, ErrA | ErrB]
}
