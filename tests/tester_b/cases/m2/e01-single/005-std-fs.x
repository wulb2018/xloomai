// case: 单文件模块可以 use std.fs
// stage: names
// expect: ok
use std.fs

fn show() {
    log(fs.join(folder: "a", name: "b.txt"))
}
