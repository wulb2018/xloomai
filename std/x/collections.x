// 标准库 std.collections：列表的常用操作（spec/std.md 第 5 节）。List、Map 自带的方法见 types.md 附录 A。

/// 一对值。
pub record Pair[A, B] {
    /// 左边的值。
    left: A
    /// 右边的值。
    right: B
}

/// 列表里的一项和它的位置，`enumerate()` 得到的。
pub record Indexed[T] {
    /// 位置，从 0 数。
    index: I64
    /// 这一项。
    value: T
}

/// 映射里的一个键和它的值，`entries()` 得到的。
pub record Entry[K, V] {
    /// 键。
    key: K
    /// 值。
    value: V
}

/// 一个列表分成的两部分，`partition(...)` 得到的。
pub record Partition[T] {
    /// 符合条件的。
    matched: List[T]
    /// 其余的。
    rest: List[T]
}

/// 把两个值组成一对。
pub fn pair[A, B](left: A, right: B) -> Pair[A, B] {
    return Pair { left: left, right: right }
}

/// 从 `start` 到 `end`（不含）的整数。`end` 不大于 `start` 时是空列表。
pub fn range(start: I64, end: I64) -> List[I64] {
    var out: List[I64] = []
    var i = start
    while i < end {
        out.push(i)
        set i = i + 1
    }
    return out
}

/// 所有元素的和。空列表的和是 0；溢出时断线。
pub fn sum(xs: List[I64]) -> I64 {
    var total: I64 = 0
    for x in xs {
        set total = total + x
    }
    return total
}

/// 两个列表按位置配对，长度取较短的那个。
pub fn zip[A, B](left: List[A], right: List[B]) -> List[Pair[A, B]] {
    var out: List[Pair[A, B]] = []
    var i = 0
    while i < left.len() and i < right.len() {
        out.push(Pair { left: left[i], right: right[i] })
        set i = i + 1
    }
    return out
}

/// `a` 后面接上 `b`。
pub fn concat[T](a: List[T], b: List[T]) -> List[T] {
    var out: List[T] = []
    for x in a {
        out.push(x)
    }
    for x in b {
        out.push(x)
    }
    return out
}

/// 把一对对值做成映射，左边是键，右边是值。键重复时用后面的值。
pub fn to_map[K: Hash, V](pairs: List[Pair[K, V]]) -> Map[K, V] {
    var out: Map[K, V] = Map.new()
    for p in pairs {
        out.insert(key: p.left, value: p.right)
    }
    return out
}
