// case: 单文件模块可以 use std.text
// stage: names
// expect: ok
use std.text

fn show() {
    log(text.join())
}
