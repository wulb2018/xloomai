// case: 局部名字与 use 的称呼同名
// stage: names
// expect: error X0173 @ 11
use std.text

fn f(s: String) -> I64 {
    const n = text.parse_int(s) else {
        return 0
    }
    if true {
        const text = "a"
        log(text)
    }
    return n
}
