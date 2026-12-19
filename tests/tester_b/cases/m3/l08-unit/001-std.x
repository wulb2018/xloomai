// case: 调用标准库函数还不支持降级
// stage: lower
// expect: error X1101 @ 7
use std.math

fn f() -> F64 {
    return math.sqrt(x: 4.0)
}
