// case: 函数里不能写膜的赋值
// stage: types
// expect: error X0442 @ 18
/// 画面。
membrane View @1 {
    from shared "portal"
    field mode: U8 at 4 write
}

/// 盒子。
strand Box @1 {
    need screen: View@1

    weave {
    }

    fn go() {
        screen.mode <~ 1
    }
}
