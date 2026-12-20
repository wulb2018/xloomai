// case: T3 C1 标准库不存在成员、私有成员、未知 std 模块、未用 use 报错
// stage: types
// expect: error X0162 @ 13
// expect: error X0160 @ 14
// expect: error X0170 @ 18
// expect: error X0171 @ 19
// expect: error X0171 @ 20
// expect: error X0171 @ 21

use std.math
use std.text
use std.time
use std.collections
use std.network

/// 检查标准库名字解析错误诊断。
fn check_errs() {
    const a = math.no_such_fn(1.0)
    const b = text.float_of("1.0")
    const c = time.now_ns()
    const d = text.char_of(65)
    log("\{a},\{b},\{c},\{d}")
}
