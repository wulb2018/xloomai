// case: std.fs 现已实现并照常类型检查
// stage: types
// expect: ok
use std.fs

fn f() -> String {
    return fs.join(folder: "a", name: "b.txt")
}
