// case: 可选依赖用在 during 以外
// stage: types
// expect: error X0451 @ 18
/// 画面。
interface View @1 {
    /// 读。
    fn read() -> I64
}

/// 盒子。
strand Box @1 {
    need screen: View@1 optional

    weave {
    }

    fn go() -> I64 {
        return screen.read()
    }
}
