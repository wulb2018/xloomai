// case: M6 B1 不存在的类型只报 X0170，不另报 X0612
// stage: types
// expect: error X0170 @ 8

/// 不存在的类型只报原错，不另报 X0612。
membrane UnknownTypeMem @1 {
    from shared "Local\\unknown_type_mem"
    field f_bad: NoSuchType at 0 read
}
