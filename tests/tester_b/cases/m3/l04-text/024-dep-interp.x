// case: 依赖不能整体写进插值
// stage: types
// expect: error X0322 @ 15
/// 画布。
interface Canvas @1 {
    /// 宽度。
    fn width() -> I64
}

/// 盒子。
strand Box @1 {
    need canvas: Canvas@1

    weave {
        log("\{canvas}")
    }
}
