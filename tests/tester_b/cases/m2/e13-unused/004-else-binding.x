// case: else 绑定没用到
// stage: names
// expect: error X0174 @ 7
use std.text

fn f(s: String) -> I64 {
    const parsed = text.parse_int(s) else |e| {
        log("bad")
        return 0
    }
    return parsed
}
