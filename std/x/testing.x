// std.testing：测试用的辅助函数（spec/testing.md 第 4 节）。只能在测试文件里使用。

/// 任何线的句柄。测试里 `weave 线名` 得到的句柄传给这个类型的参数时自动转换。
pub distinct Handle = I64

/// 用 JSON 调用工具时的失败。
pub choice ToolErr {
    /// 参数不符合工具说明（宿主按 Schema 拒绝），或者不满足工具入口检查的限制。
    bad_args(message: String)
    /// 工具执行失败（`?`、`fail`、`cancel`）。
    failed(message: String)
    /// 这根线没有这个工具。
    no_tool
    /// 这根线没有激活（必需的依赖缺席）。
    inactive
}

/// 宿主对 JSON 调用的回答（xir.md 14.2 的 `host.tool_json`）。
record Reply {
    status: I64
    text: String
}

/// 像模型那样用 JSON 调用工具：先按工具说明校验参数，再经工具的入口执行。成功时返回结果的 JSON。
/// h: 线的句柄
/// name: 工具的名字
/// args: JSON 写的参数，例如 `{"by": 3}`
pub fn call_json(h: Handle, name: String, args: String) -> Result[String, ToolErr] {
    const r = call_raw(h: h, name: name, args: args)
    if r.status == 0 {
        return ok(r.text)
    }
    if r.status == 1 {
        return err(ToolErr.bad_args(message: r.text))
    }
    if r.status == 3 {
        return err(ToolErr.no_tool)
    }
    if r.status == 4 {
        return err(ToolErr.inactive)
    }
    return err(ToolErr.failed(message: r.text))
}

/// 提前拆出一根线：照常撤销它的效应，依赖它的线停止激活。
/// h: 线的句柄
pub native fn remove(h: Handle)

/// 宿主的 `host.tool_json`。
native fn call_raw(h: Handle, name: String, args: String) -> Reply
