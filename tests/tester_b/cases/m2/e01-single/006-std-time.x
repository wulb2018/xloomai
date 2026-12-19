// case: 单文件模块可以 use std.time
// stage: names
// expect: ok
use std.time

fn show() {
    log(time.now())
}
