// case: N1 D2 const = fire 未使用(X0174) 与未处理 Result(X0353)
// stage: types
// expect: error X0174 @ 17
// expect: error X0353 @ 19

/// 外部接口。
interface Svc @1 {
    fn send(msg: String) -> Result[I64, String] uses fire
}

/// const = fire 语义错误用例。
strand FireConstErr @1 {
    need svc: Svc@1

    /// 测试 X0174 / X0353。
    tool run() uses fire {
        const unused = fire svc.send(msg: "a")
            compensate none
        fire svc.send(msg: "b")
            compensate none
    }
}
