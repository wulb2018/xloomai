// case: T3 C1 正常引入 std.math/text/collections/time（含别名、泛型、类型签名、std.fs/json）
// stage: types
// expect: ok

use std.math
use std.text as t
use std.collections
use std.time
use std.fs
use std.json

/// 使用标准库类型作签名的函数。
fn use_types(p: collections.Pair[I64, String], ts: time.Instant) -> I64 {
    const dur = time.since(ts)
    log("\{dur}")
    const n = t.parse_int(p.right) else {
        return p.left
    }
    return math.max(a: p.left, b: n)
}

/// 包装 parse_int 返回 Result。
fn try_parse(s: String) -> Result[I64, t.NumErr] {
    const v = t.parse_int(s)?
    return ok(v)
}

/// 测试 std.math / text / collections / time / fs / json。
strand StdOk @1 {
    /// 综合工具。
    tool run(s: String) -> F64 {
        const p = collections.pair(left: 1, right: s)
        const now = time.now()
        const x = use_types(p: p, ts: now)
        const m = match try_parse(s) {
            ok(v) => v
            err(e) => match e {
                t.NumErr.empty => 0
                t.NumErr.invalid => -1
                t.NumErr.out_of_range => -2
            }
        }
        const fs_val = fs.join(folder: "a", name: "b.txt")
        const js_val = json.parse("{}")
        log("\{x},\{m},\{fs_val},\{js_val}")
        return math.pi + math.max(a: 1.0, b: 2.0) + math.sqrt(4.0)
    }
}
