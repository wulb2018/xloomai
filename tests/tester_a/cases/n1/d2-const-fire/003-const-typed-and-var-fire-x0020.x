// case: N1 D2 const 带类型或 var = fire 报 X0020
// stage: syntax
// expect: error X0020 @ 17
// expect: error X0020 @ 19

/// 接口。
interface Svc @1 {
    fn send() -> I64 uses fire
}

/// 语法错误用例。
strand FireSyntaxErr @1 {
    need svc: Svc@1

    /// const 带类型与 var 均报 X0020。
    tool run() uses fire {
        const a: I64 = fire svc.send()
            compensate none
        var b = fire svc.send()
            compensate none
    }
}
