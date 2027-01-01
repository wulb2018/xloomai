// 预置类型的方法里用 X 写的那一部分（spec/types.md 附录 A）。这个模块不能 `use`：方法直接用。
// 每个方法的签名在 compiler/sema/src/builtin.rs 里也有一份，给编辑器和诊断用，两边要一致。

use std.collections
use std.text

/// 第 `start` 到 `end`（不含）项，另做一个列表。超出范围的部分忽略。
pub fn (xs: List[T]) slice(start: I64, end: I64) -> List[T] {
    var out: List[T] = []
    var i = start
    if i < 0 {
        set i = 0
    }
    while i < end and i < xs.len() {
        out.push(xs[i])
        set i = i + 1
    }
    return out
}

/// 每 `size` 项分成一块，最后一块可能不满。`size` 小于 1 时断线。
pub fn (xs: List[T]) chunks(size: I64) -> List[List[T]] {
    if size < 1 {
        fail("chunks: size must be at least 1")
    }
    var out: List[List[T]] = []
    var i = 0
    while i < xs.len() {
        // 剩下的不到一块时先停：`i + size` 可能溢出。
        if size >= xs.len() - i {
            out.push(xs.slice(start: i, end: xs.len()))
            break
        }
        out.push(xs.slice(start: i, end: i + size))
        set i = i + size
    }
    return out
}

/// 每相邻的 `size` 项组成一个窗口，每次往后挪一项。不到 `size` 项时没有窗口；`size` 小于 1 时断线。
pub fn (xs: List[T]) windows(size: I64) -> List[List[T]] {
    if size < 1 {
        fail("windows: size must be at least 1")
    }
    var out: List[List[T]] = []
    var i = 0
    while size <= xs.len() - i {
        out.push(xs.slice(start: i, end: i + size))
        set i = i + 1
    }
    return out
}

/// 去掉重复的项，留下最先出现的。
pub fn (xs: List[T]) unique[T: Hash]() -> List[T] {
    var seen: Map[T, Bool] = Map.new()
    var out: List[T] = []
    for x in xs {
        if not seen.contains(x) {
            seen.insert(key: x, value: true)
            out.push(x)
        }
    }
    return out
}

/// 在从小到大排好的列表里找 `item`，得到它的位置；有几项相同时是最前面的。没排好的列表，结果不一定对。
pub fn (xs: List[T]) binary_search[T: Order](item: T) -> Option[I64] {
    var lo = 0
    var hi = xs.len()
    while lo < hi {
        const mid = lo + ((hi - lo) / 2)
        if xs[mid] < item {
            set lo = mid + 1
        } else {
            set hi = mid
        }
    }
    if lo < xs.len() and xs[lo] == item {
        return some(lo)
    }
    return none
}

/// 每一项和它的位置。
pub fn (xs: List[T]) enumerate() -> List[collections.Indexed[T]] {
    var out: List[collections.Indexed[T]] = []
    for x in xs {
        out.push(collections.Indexed { index: out.len(), value: x })
    }
    return out
}

/// 把 `items` 的各项接在后面。
pub fn (var xs: List[T]) extend(items: List[T]) {
    for x in items {
        xs.push(x)
    }
}

/// 交换第 `a` 项和第 `b` 项。越界时断线。
pub fn (var xs: List[T]) swap(a: I64, b: I64) {
    const x = xs[a]
    set xs[a] = xs[b]
    set xs[b] = x
}

/// 每个键和它的值，按插入的顺序。
pub fn (m: Map[K, V]) entries[K: Hash]() -> List[collections.Entry[K, V]] {
    const keys = m.keys()
    const values = m.values()
    var out: List[collections.Entry[K, V]] = []
    for i in 0..keys.len() {
        out.push(collections.Entry { key: keys[i], value: values[i] })
    }
    return out
}

/// 去掉开头的空白。
pub fn (s: String) trim_start() -> String {
    // 在末尾放一个不是空白的字符，`trim` 就只动开头。
    const kept = "\{s}|".trim().bytes()
    return text.decode_lossy(kept.slice(start: 0, end: kept.len() - 1))
}

/// 去掉末尾的空白。
pub fn (s: String) trim_end() -> String {
    const kept = "|\{s}".trim().bytes()
    return text.decode_lossy(kept.slice(start: 1, end: kept.len()))
}

/// 有值时是 `ok`，没有时是 `err(error)`。
pub fn (o: Option[T]) ok_or[E](error: E) -> Result[T, E] {
    return match o {
        some(v) => ok(v)
        none => err(error)
    }
}

/// 成功的值；失败时是 `none`。
pub fn (r: Result[T, E]) ok() -> Option[T] {
    return match r {
        ok(v) => some(v)
        err(_) => none
    }
}

/// 失败的原因；成功时是 `none`。
pub fn (r: Result[T, E]) err() -> Option[E] {
    return match r {
        ok(_) => none
        err(e) => some(e)
    }
}
