// case: 可选依赖可以在 during 里用
// stage: types
// expect: ok
/// 画面。
interface View @1 {
    /// 读。
    fn read() -> I64
}

/// 盒子。
strand Box @1 {
    need screen: View@1 optional

    weave {
        during screen {
            const n = screen.read()
            log("\{n}")
        }
    }
}
