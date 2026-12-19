// case: 需要值的地方写了模块
// stage: names
// expect: error X0175 @ 7
use std.math

fn f() {
    const a = math
    log("\{a}")
}
