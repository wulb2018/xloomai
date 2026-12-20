// case: M6 B2 重叠字段在后写字段上报 X0614
// stage: types
// expect: error X0614 @ 20
// expect: error X0614 @ 22
// expect: error X0614 @ 24
// expect: error X0614 @ 26

/// 8 字节记录（[32, 40)）。
record PairU32 {
    x: U32
    y: U32
}

/// 重叠字段在后写的字段上报 X0614。
membrane BadOverlap @1 {
    from shared "Local\\bad_overlap"
    field base_a: U32 at 0 read
    field adj_ok: U32 at 4 read
    field gap_ok: U32 at 16 read
    field same_off: U32 at 0 read
    field wide: U64 at 64 read
    field partial: U32 at 68 read
    field big_rec: PairU32 at 32 read
    field inside_rec: U32 at 36 read
    field later_first: U64 at 128 read
    field earlier_overlap: U32 at 128 read
}
