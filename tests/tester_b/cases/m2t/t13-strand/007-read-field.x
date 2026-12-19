// case: 只读的膜字段不能改
// stage: types
// expect: error X0610 @ 15
/// 画面。
membrane View @1 {
    from shared "portal"
    field fps: F32 at 8 read
}

/// 盒子。
strand Box @1 {
    need screen: View@1

    weave {
        screen.fps <~ 1.0
    }
}
