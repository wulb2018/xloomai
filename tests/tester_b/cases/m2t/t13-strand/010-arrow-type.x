// case: 箭头右边的类型要和字段一致
// stage: types
// expect: error X0320 @ 15
/// 画面。
membrane View @1 {
    from shared "portal"
    field mode: U8 at 4 write
}

/// 盒子。
strand Box @1 {
    need screen: View@1

    weave {
        screen.mode <~ "no"
    }
}
