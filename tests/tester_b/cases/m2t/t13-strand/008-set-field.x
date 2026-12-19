// case: 膜的字段不能用 set 改
// stage: types
// expect: error X0611 @ 15
/// 画面。
membrane View @1 {
    from shared "portal"
    field mode: U8 at 4 write
}

/// 盒子。
strand Box @1 {
    need screen: View@1

    weave {
        set screen.mode = 1
    }
}
