// case: 单文件模块可以 use std.math
// stage: names
// expect: ok
use std.math

fn show() {
    log(math.sqrt(1.0))
}
