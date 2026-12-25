// 示例：边收边显示。覆盖：net.Live、EventReader、读到一半时别的工具照常能调用（net.md 第 5 节）

use std.net

/// 边收边显示的问答。
strand Chat @1 {
    need live: net.Live@1

    var shown: String = ""

    /// 问一句。回答一边来，一边放进 `shown`。
    /// body: 请求的 JSON，里面写了 "stream": true
    tool ask(body: String) -> Result[Unit, net.NetErr] uses fire {
        set shown = copy("")
        const req = net.Request.post(
            url: "https://api.example.com/v1/chat",
            body: body,
            content_type: "application/json",
        )
        resource s = fire live.open_send(req.with_bearer(key: "model"))?
            compensate none
        var reader = net.EventReader.new()
        while true {
            match live.next(s.id)? {
                none => {
                    break
                }
                some(part) => {
                    for e in reader.feed(part) {
                        set shown = copy("\{shown}\{e.data}")
                    }
                }
            }
        }
        live.close(s.id)
        return ok(())
    }

    /// 到现在为止的回答。界面隔一会儿来取一次。
    tool so_far() -> String {
        return shown
    }
}
