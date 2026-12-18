// case: 测试说明含插值报 X0020
// stage: syntax
// expect: error X0020 @ 4
test "a\{b}" {
    expect true
}