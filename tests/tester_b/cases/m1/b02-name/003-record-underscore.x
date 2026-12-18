// case: 类型名不能含下划线
// stage: syntax
// expect: error X0101 @ 4
record Foo_Bar {
    n: I64
}
