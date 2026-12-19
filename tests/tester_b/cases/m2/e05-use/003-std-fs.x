// case: use std.模块
// stage: names
// expect: ok
use std.fs

fn show() {
    log(fs.read())
}
