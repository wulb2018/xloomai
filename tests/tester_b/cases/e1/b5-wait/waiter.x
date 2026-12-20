// case: during 等待期间工具仍可调用
// stage: lower
// expect: ok
/// 画面。
interface View @1 {
    /// 读。
    fn read() -> I64
}

/// 等待画面。
strand Waiter @1 {
    need screen: View@1 optional

    weave {
        during screen {
            wait 200ms
            const n = screen.read()
            log("\{n}")
        }
    }

    /// 固定返回 42。
    tool ping() -> I64 {
        return 42
    }
}
