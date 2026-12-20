// case: M6 B1 禁止放入膜的标量、容器与选择类型报 X0612
// stage: types
// expect: error X0612 @ 31
// expect: error X0612 @ 32
// expect: error X0612 @ 33
// expect: error X0612 @ 34
// expect: error X0612 @ 35
// expect: error X0612 @ 36
// expect: error X0612 @ 37
// expect: error X0612 @ 38
// expect: error X0612 @ 39
// expect: error X0612 @ 40
// expect: error X0612 @ 41
// expect: error X0612 @ 42

/// 无数据选择。
choice UnitCh {
    a
    b
}

/// 带数据选择。
choice DataCh {
    none_val
    some_val(n: I32)
}

/// 禁止放入膜的各类类型。
membrane BadTypes @1 {
    from shared "Local\\bad_types"
    field f_str: String at 0 read
    field f_bytes: Bytes at 16 read
    field f_list: List[I32] at 32 read
    field f_map: Map[String, I32] at 48 read
    field f_opt: Option[I32] at 64 read
    field f_res: Result[I32, String] at 80 read
    field f_uch: UnitCh at 96 read
    field f_dch: DataCh at 112 read
    field f_char: Char at 128 read
    field f_dur: Duration at 144 read
    field f_tok: Tokens at 160 read
    field f_unit: Unit at 176 read
}
