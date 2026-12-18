// case: 公开的函数缺少文档
// stage: syntax
// expect: error X0901 @ 4
pub fn load() -> I64 {
    return 1
}
