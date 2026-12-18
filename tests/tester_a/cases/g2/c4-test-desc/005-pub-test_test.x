// case: test 前面不能加 pub，报 X0020
// stage: syntax
// expect: error X0020 @ 5
/// 文档。
pub test "公开测试" {
    expect true
}