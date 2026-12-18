// case: 普通文件（非 _test.x）顶层写 test 报 X0026
// stage: syntax
// expect: error X0026 @ 4
test "不应出现在普通文件" {
    expect true
}