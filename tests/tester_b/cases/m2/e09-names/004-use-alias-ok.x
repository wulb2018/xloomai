// case: use 的称呼能找到
// stage: names
// expect: ok
use std.text as words

fn f(s: String) -> I64 {
    const n = words.parse_int(s) else {
        return 0
    }
    return n
}
