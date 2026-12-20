// case: 单文件模块可以 use std.collections
// stage: names
// expect: ok
use std.collections

fn show() {
    log("\{collections.sum([])}")
}
