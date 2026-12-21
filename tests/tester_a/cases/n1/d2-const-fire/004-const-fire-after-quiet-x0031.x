// case: N1 D2 const = fire ... after quiet 报 X0031
// stage: syntax
// expect: error X0031 @ 16

/// 外部接口。
interface Svc @1 {
    fn send(msg: String) -> Result[I64, String] uses fire
}

/// after quiet 不能取结果。
strand FireQuietErr @1 {
    need svc: Svc@1

    /// 测试 X0031。
    tool run() uses fire {
        const q = fire svc.send(msg: "c")
            compensate none
            after quiet
        log("\{q}")
    }
}
