// case: M6 B1 合法膜字段类型（标量、嵌套区分类型、标量记录、嵌套记录、泛型记录实例）
// stage: types
// expect: ok

/// 区分类型。
distinct Level = U16

/// 嵌套区分类型。
distinct DeepLevel = Level

/// 标量记录。
record Vec2 {
    x: F32
    y: F32
}

/// 嵌套记录。
record Pose {
    pos: Vec2
    flag: Bool
}

/// 泛型记录。
record Pair[T] {
    a: T
    b: T
}

/// 合法膜字段类型。
membrane ValidMem @1 {
    from shared "Local\\valid_mem"
    field f_bool: Bool at 0 read
    field f_i8: I8 at 1 read
    field f_u8: U8 at 2 read
    field f_i16: I16 at 4 read
    field f_u16: U16 at 6 read
    field f_i32: I32 at 8 read
    field f_u32: U32 at 12 read
    field f_i64: I64 at 16 read
    field f_u64: U64 at 24 read
    field f_f32: F32 at 32 read
    field f_f64: F64 at 40 read
    field f_dist: Level at 48 read
    field f_deep: DeepLevel at 50 read
    field f_rec: Pose at 56 read
    field f_gen: Pair[F64] at 72 read
}
