// 问大模型。key 由宿主保管，程序里只有它的名字（net.md 3.1）。
use std.json
use std.net

/// 发给模型的一句话。
record Message {
    /// 谁说的：`user` 或 `assistant`。
    role: String
    /// 内容。
    content: String
}

/// 请求的正文。
record Ask {
    /// 用哪个模型。
    model: String
    /// 最多回答多长。
    max_tokens: I64
    /// 到现在为止的对话。
    messages: List[Message]
}

/// 模型服务返回了错误。
choice AskErr {
    /// 状态码和回答的正文。
    status(code: U16, body: String)
}

/// 问大模型的线。
strand Model @1 {
    need http: net.Http@1

    /// 问一句话，返回回答的 JSON。
    /// text: 要问的话
    tool ask(text: String) -> Result[String, net.NetErr | AskErr] uses fire {
        const body = json.encode(
            Ask {
                model: "demo",
                max_tokens: 1024,
                messages: [Message { role: "user", content: text }],
            },
        )
        const req = net.Request.post(
            url: "https://api.example.com/v1/messages",
            body: body,
            content_type: "application/json",
        )
        const r = fire http.send(req.with_key(header: "x-api-key", key: "model"))?
            compensate none
        if not r.is_ok() {
            return err(AskErr.status(code: r.status, body: r.text()))
        }
        return ok(r.text())
    }
}
