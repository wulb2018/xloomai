// case: 标准库的参数和结果暂不检查
// stage: types
// expect: ok
use std.fs

fn f() -> I64 {
    return fs.read("a.txt")
}
