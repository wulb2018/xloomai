// case: 保留字 together 不能用作记录字段名
// stage: syntax
// expect: error X0020 @ 5
record Box {
    together: I64
}