// case: M6 B1 字段类型或区分类型底层带限制报 X0612
// stage: types
// expect: error X0612 @ 12
// expect: error X0612 @ 13

/// 底层带限制的区分类型。
distinct Pos = I64 in 1..=100

/// 带限制的字段不能放进膜。
membrane BadRefMem @1 {
    from shared "Local\\bad_ref_mem"
    field f_direct: I64 in 0..=10 at 0 read
    field f_dist: Pos at 16 read
}
