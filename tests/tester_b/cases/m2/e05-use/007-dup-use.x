// case: 两个 use 使用同一个称呼
// stage: names
// expect: error X0161 @ 5
use std.text
use std.text

fn show() {
    log(text.join())
}
