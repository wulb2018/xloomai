// case: 标准库的参数和结果暂不检查
// stage: types
// expect: ok
use std.text

fn f() -> I64 {
    return text.parse_int(s: "1")
}
