// case: 字段名必须是 snake_case
// stage: syntax
// expect: error X0103 @ 5
record Good {
    BadField: I64
}
