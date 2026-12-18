// case: v0.2 保留字 expect 不能用作记录字段名
// stage: syntax
// expect: error X0020 @ 5
record Foo {
    expect: I64
}