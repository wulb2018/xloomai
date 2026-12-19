// case: use 的称呼与本模块顶层声明同名
// stage: names
// expect: error X0161 @ 4
use std.text as helper

fn helper() -> I64 {
    return 1
}
