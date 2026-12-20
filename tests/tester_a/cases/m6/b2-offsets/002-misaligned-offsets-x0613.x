// case: M6 B2 未对齐与超 U64 范围的偏移报 X0613
// stage: types
// expect: error X0613 @ 17
// expect: error X0613 @ 18
// expect: error X0613 @ 19
// expect: error X0613 @ 20

/// 最大字段 8 字节对齐的记录。
record Rec8 {
    a: U8
    b: F64
}

/// 对齐与超出 U64 范围的偏移报错 X0613。
membrane BadAlign @1 {
    from shared "Local\\bad_align"
    field odd_u16: U16 at 1 read
    field bad_f64: F64 at 4 read
    field bad_rec: Rec8 at 12 read
    field huge: U8 at 18446744073709551616 read
}
