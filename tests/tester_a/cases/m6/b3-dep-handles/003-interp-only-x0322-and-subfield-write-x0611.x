// case: M6 B3 插值仅报 X0322、写子字段报 X0611
// stage: types
// expect: error X0322 @ 23
// expect: error X0611 @ 24

/// 坐标记录。
record Pos {
    x: F32
    y: F32
}

/// 膜。
membrane Eng @1 {
    from shared "Local\\b3_sub"
    field pos: Pos at 0 write
}

/// 插值只报 X0322，写子字段报 X0611。
strand InterpAndSub @1 {
    need eng: Eng@1

    weave {
        log("\{eng}")
        eng.pos.x <~ 1.0
    }
}
