// case: 测试说明支持中文和转义字符
// stage: syntax
// expect: ok
test "中文说明\n第二行\t制表" {
    expect true
}