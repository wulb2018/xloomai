// case: 可写的膜字段用箭头修改
// stage: types
// expect: ok
/// 画面。
membrane View @1 {
    from shared "portal"
    field mode: U8 at 4 write
}

/// 盒子。
strand Box @1 {
    need screen: View@1

    weave {
        screen.mode <~ 1
    }
}
