// case: use 标准库名单以外的 std 模块
// stage: names
// expect: error X0160 @ 4
use std.network

fn show() {
    log(network.read())
}
