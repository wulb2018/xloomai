// case: 单文件模块可以 use std.fs
// stage: names
// expect: ok
use std.fs

fn show() {
    log(fs.read())
}
