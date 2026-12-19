// case: 单文件模块 use 标准库以外的名字
// stage: names
// expect: error X0160 @ 4
use shop

fn caller() -> I64 {
    return shop.answer()
}
