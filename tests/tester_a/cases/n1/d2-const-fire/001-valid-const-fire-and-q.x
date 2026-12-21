// case: N1 D2 const 名字 = fire 合法写法（含 ?、compensate 用 it、Result 不报 X0353）
// stage: types
// expect: ok

/// 外部接口。
interface Svc @1 {
    fn send(msg: String) -> Result[I64, String] uses fire
    fn undo_send(id: I64) uses fire
}

/// const = fire 合法用例。
strand FireConstOk @1 {
    need svc: Svc@1

    /// 捕获 Result 与 ? 解包，并在 compensate 中使用 it。
    tool run() -> Result[I64, String] uses fire {
        const raw = fire svc.send(msg: "a")
            compensate none
        const id = fire svc.send(msg: "b")?
            compensate svc.undo_send(id: it)
        log("\{raw}")
        return ok(id)
    }
}
