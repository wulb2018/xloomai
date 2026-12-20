// case: 调用标准库函数还不支持降级
// stage: lower
// expect: error X1101 @ 7
use std.fs

fn f() -> String {
    return fs.read("a.txt")
}
