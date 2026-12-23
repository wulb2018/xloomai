// case: std.fs 现已支持正常降级
// stage: lower
// expect: ok
use std.fs

fn f() -> String {
    return fs.join(folder: "a", name: "b.txt")
}
