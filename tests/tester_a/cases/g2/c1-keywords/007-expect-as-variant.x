// case: 保留字 expect 不能用作选择分支名
// stage: syntax
// expect: error X0020 @ 5
choice Status {
    expect
}