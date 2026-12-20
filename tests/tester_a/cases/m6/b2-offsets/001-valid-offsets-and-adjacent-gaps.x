// case: M6 B2 合法偏移写法（十进制、0x、0b、下划线、无序、首尾相接、空隙）
// stage: types
// expect: ok

/// 含 8 字节对齐字段的记录。
record Align8 {
    tag: U8
    val: I64
}

/// 合法偏移写法：十进制、0x、0b、带下划线、无序、首尾相接、有空隙。
membrane GoodOffsets @1 {
    from shared "Local\\good_offsets"
    field later: U32 at 0x04 read
    field first: U32 at 0b0000 read
    field aligned_rec: Align8 at 0x10 read
    field spaced: U16 at 1_024 read
}
