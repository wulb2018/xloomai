// case: M6 B1 记录和泛型实例内藏非法类型报 X0612
// stage: types
// expect: error X0612 @ 21
// expect: error X0612 @ 22

/// 含非法字段的记录。
record BadRec {
    ok_num: I32
    bad_str: String
}

/// 泛型记录。
record Pair[T] {
    a: T
    b: T
}

/// 记录和泛型实例中藏着不可放进膜的类型。
membrane BadRecMem @1 {
    from shared "Local\\bad_rec_mem"
    field f_rec: BadRec at 0 read
    field f_gen: Pair[String] at 64 read
}
