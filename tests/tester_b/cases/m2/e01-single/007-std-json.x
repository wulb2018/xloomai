// case: 单文件模块可以 use std.json
// stage: names
// expect: ok
use std.json

fn show() {
    log(json.parse())
}
