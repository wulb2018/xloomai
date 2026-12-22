# 联网：HTTP、JSON、调用大模型、对外提供网页

目录：1 要点 · 2 发请求 · 3 调用大模型（Anthropic 与 OpenAI 兼容） · 4 让模型按格式回答 · 5 对外提供网页

## 1　要点

- 线写 `need http: net.Http@1`，由宿主提供。**必须是包**，并在 `x.pack` 里写明能连哪里，否则报 X0480。
- 读用 `http.get(url)`、`http.read(req)`；会改变外界的用 `fire http.send(req)`。POST 一律用 `send`，哪怕只是查询。
- 404、500 不是 `err`，要看 `r.status` 或 `r.is_ok()`。`err` 只表示没有拿到回答。
- 默认超时 30 秒（`net.default_timeout`）。**调用大模型要加长**：`var req = ...`，然后 `set req.timeout = 5min`。
- **key 不要写在代码里**，也不要让用户把 key 传给工具。在 `x.pack` 写 `allow key "名字"`，请求上用 `with_key` 或 `with_bearer`，由宿主在发送时填上，程序看不到内容。
- 只支持 HTTP 和 HTTPS，没有流式回答、WebSocket。回答最大 16 MiB。

`x.pack` 里和网络有关的行：

```text
allow net "api.example.com:443"     能连的地址；"*" 表示任何地址，"*.example.com" 表示子域名
allow key "model"                   能用的 key 的名字，小写字母、数字、- 和 _
listen "127.0.0.1:8080" to Web.page 把端口接到线 Web 的 give 键 page
```

## 2　发请求

`net.Request` 的字段：`method: Method`、`url`、`headers: List[Header]`、`body: Bytes`、`timeout`。`Method` 的分支：`get`、`head`、`post`、`put`、`patch`、`delete`。`Header` 有 `name`、`value`。要发 PUT、DELETE，先用 `post` 或 `get` 构造，再 `set req.method = net.Method.put`。

| 写法 | 说明 |
|---|---|
| `net.Request.get(url)` | GET |
| `net.Request.post(url: u, body: s, content_type: "application/json")` | POST 文字 |
| `req.with_header(name: n, value: v)` | 加一个头部，返回新的请求；同名的会换掉 |
| `req.with_key(header: "x-api-key", key: "model")` | 头部的值是宿主保管的 key |
| `req.with_bearer("model")` | `authorization: Bearer` 加上 key |
| `r.status`、`r.is_ok()`、`r.text()`、`r.header(name)` | 看回答。`net.Response` 的字段是 `status`、`headers`、`body: Bytes` |
| `net.Response.of_text(s)`、`net.Response.of_json(s)`、`net.Response.empty(404)` | 造一个回答，写网页服务和测试时用 |

`net.NetErr` 的分支：`denied(addr)`（没有权限，或者 key 不能用）、`bad_url(reason)`、`dns`、`refused`、`tls`、`timeout`、`closed`、`too_large`、`not_read`。

```pack weather/x.pack
pack weather @0.1.0
allow net "api.example.com:443"
```

```x weather/weather.x
use std.json
use std.net

/// 一个城市的天气。
pub record Report {
    city: String
    temp: F64
    rain: Option[Bool]
}

/// 没查到的原因。
pub choice WeatherErr {
    /// 服务回答了错误的状态码。
    status(code: U16)
}

/// 查天气。
strand Weather @1 {
    need http: net.Http@1

    /// 查一个城市现在的天气。
    /// city: 城市的拼音，例如 beijing
    tool now(city: String len 1..=50) -> Result[Report, net.NetErr | WeatherErr | json.JsonErr] {
        const r = http.get("https://api.example.com/w?city=\{city}")?
        if not r.is_ok() {
            return err(WeatherErr.status(code: r.status))
        }
        return ok(json.decode[Report](r.text())?)
    }
}
```

网址里的参数不会自动转义，`std.net` 也没有转义函数。值里可能有空格、中文、`&` 时，优先改用 POST 加 JSON。

## 3　调用大模型

把模型包成一个接口，应用只依赖接口。这样换服务商、写测试都不用动应用。下面这个包可以整个照抄，只改 `x.pack` 的地址和 `config.x`。

```pack chat/x.pack
pack chat @0.1.0
allow net "api.anthropic.com:443"
allow net "api.openai.com:443"
allow key "model"
```

```x chat/config.x
// 用哪个服务、哪个模型。按用户的要求改。
const anthropic_url = "https://api.anthropic.com/v1/messages"
const anthropic_model = "claude-opus-5-6"
const openai_url = "https://api.openai.com/v1/chat/completions"
const openai_model = "填用户指定的模型名"
```

```x chat/model.x
/// 对话里的一句话。
pub record Message {
    /// `user` 或 `assistant`。
    role: String
    content: String
}

/// 模型没有回答的原因。
pub choice ModelErr {
    /// 连不上服务。
    network(reason: String)
    /// 服务报错。
    service(code: U16, body: String)
    /// 回答不完整：太长被截断，或者模型拒绝回答。
    stopped(reason: String)
    /// 看不懂回答的格式。
    format(reason: String)
}

/// 会回答问题的模型。
pub interface Model @1 {
    /// 回答一次。
    /// system: 给模型的总要求
    /// messages: 到现在为止的对话，最后一句是 user 说的
    fn ask(system: String, messages: List[Message]) -> Result[String, ModelErr] uses fire
}
```

```x chat/anthropic.x
use std.json
use std.net
use std.text

record AnthropicAsk {
    model: String
    max_tokens: I64
    system: String
    messages: List[Message]
}

record Block {
    type: String
    text: Option[String]
}

record AnthropicReply {
    content: List[Block]
    stop_reason: Option[String]
}

/// Anthropic 的模型。
strand Anthropic @1 {
    need http: net.Http@1
    /// 模型。
    give model: Model@1

    weave {
        provide model = self
    }

    fn ask(system: String, messages: List[Message]) -> Result[String, ModelErr] uses fire {
        const body = json.encode(AnthropicAsk {
            model: anthropic_model,
            max_tokens: 16000,
            system: system,
            messages: messages,
        })
        var req = net.Request.post(url: anthropic_url, body: body, content_type: "application/json")
        set req.timeout = 10min
        set req = req.with_header(
            name: "anthropic-version",
            value: "2026-10-21",
        ).with_key(header: "x-api-key", key: "model")
        const sent = fire http.send(req)
            compensate none
        const r = sent else |e| {
            return err(ModelErr.network(reason: "\{e}"))
        }
        if not r.is_ok() {
            return err(ModelErr.service(code: r.status, body: r.text()))
        }
        return read_anthropic(r.text())
    }
}

/// 取出文字。第一块可能是思考过程，所以按 type 找，不按位置取。
fn read_anthropic(body: String) -> Result[String, ModelErr] {
    const reply = json.decode[AnthropicReply](body) else |e| {
        return err(ModelErr.format(reason: "\{e}"))
    }
    const why = reply.stop_reason.unwrap_or("")
    if why == "max_tokens" or why == "refusal" {
        return err(ModelErr.stopped(reason: why))
    }
    const parts = reply.content.filter(|b| b.type == "text").map(|b| b.text.unwrap_or(""))
    return ok(text.join(parts: parts, sep: ""))
}
```

```x chat/openai.x
use std.json
use std.net

record OpenAiAsk {
    model: String
    messages: List[Message]
}

record Choice {
    message: OpenAiMessage
    finish_reason: Option[String]
}

record OpenAiMessage {
    content: Option[String]
}

record OpenAiReply {
    choices: List[Choice]
}

/// OpenAI 兼容的模型。很多服务都用这种格式，改网址和模型名就行。
strand OpenAi @1 {
    need http: net.Http@1
    /// 模型。
    give model: Model@1

    weave {
        provide model = self
    }

    fn ask(system: String, messages: List[Message]) -> Result[String, ModelErr] uses fire {
        var all = [Message { role: "system", content: system }]
        for m in messages {
            all.push(m)
        }
        const body = json.encode(OpenAiAsk { model: openai_model, messages: all })
        var req = net.Request.post(url: openai_url, body: body, content_type: "application/json")
        set req.timeout = 10min
        const sent = fire http.send(req.with_bearer("model"))
            compensate none
        const r = sent else |e| {
            return err(ModelErr.network(reason: "\{e}"))
        }
        if not r.is_ok() {
            return err(ModelErr.service(code: r.status, body: r.text()))
        }
        return read_openai(r.text())
    }
}

fn read_openai(body: String) -> Result[String, ModelErr] {
    const reply = json.decode[OpenAiReply](body) else |e| {
        return err(ModelErr.format(reason: "\{e}"))
    }
    const first = reply.choices.first() else {
        return err(ModelErr.format(reason: "没有 choices"))
    }
    if first.finish_reason == some("length") {
        return err(ModelErr.stopped(reason: "length"))
    }
    const content = first.message.content else {
        return err(ModelErr.format(reason: "没有文字"))
    }
    return ok(content)
}
```

```x chat/chat.x
/// 记得前文的对话。
strand Chat @1 {
    need model: Model@1
    keep history: List[Message] = []

    /// 说一句话，返回模型的回答。
    /// input: 用户说的话
    tool say(input: String len 1..=4000) -> Result[String, ModelErr] uses fire {
        history.push(copy(Message { role: "user", content: input }))
        const answer = fire model.ask(system: "你是一个简洁的助手，用中文回答。", messages: history)
            compensate none
        const reply = answer else |e| {
            history.pop()
            return err(e)
        }
        history.push(copy(Message { role: "assistant", content: reply }))
        return ok(reply)
    }

    /// 忘掉前文，重新开始。
    tool forget() {
        history.clear()
    }
}
```

```x chat/chat_test.x
use std.net

/// 假的模型：重复最后一句。
strand EchoModel @1 {
    /// 模型。
    give model: Model@1

    weave {
        provide model = self
    }

    fn ask(system: String, messages: List[Message]) -> Result[String, ModelErr] uses fire {
        const last = messages.last() else {
            return err(ModelErr.format(reason: "没有消息"))
        }
        if last.content == "坏" {
            return err(ModelErr.stopped(reason: "refusal"))
        }
        return ok("\{messages.len()}:\{last.content}")
    }
}

/// 假的网络：总是回答同一段内容。
strand FakeHttp @1 {
    /// 网络。
    give http: net.Http@1

    weave {
        provide http = self
    }

    fn get(url: String) -> Result[net.Response, net.NetErr] {
        return err(net.NetErr.refused)
    }

    fn read(req: net.Request) -> Result[net.Response, net.NetErr] {
        return err(net.NetErr.refused)
    }

    fn send(req: net.Request) -> Result[net.Response, net.NetErr] uses fire {
        if req.header("x-api-key").is_none() {
            return ok(net.Response.empty(401))
        }
        return ok(
            net.Response.of_json(
                "{\"content\":[{\"type\":\"thinking\",\"thinking\":\"\"},{\"type\":\"text\",\"text\":\"你好\"}],\"stop_reason\":\"end_turn\"}",
            ),
        )
    }
}

test "记得前文" {
    weave EchoModel
    const chat = weave Chat
    const a = fire chat.say("一")
        compensate none
    expect a == ok("1:一")
    const b = fire chat.say("二")
        compensate none
    expect b == ok("3:二")
}

test "失败的那句不留在前文里" {
    weave EchoModel
    const chat = weave Chat
    const a = fire chat.say("坏")
        compensate none
    expect a == err(ModelErr.stopped(reason: "refusal"))
    const b = fire chat.say("好")
        compensate none
    expect b == ok("1:好")
}

test "Anthropic 的格式" {
    weave FakeHttp
    const m = weave Anthropic
    const r = fire m.model.ask(system: "", messages: [Message { role: "user", content: "在吗" }])
        compensate none
    expect r == ok("你好")
    expect read_anthropic(
        "{\"content\":[],\"stop_reason\":\"max_tokens\"}",
    ) == err(ModelErr.stopped(reason: "max_tokens"))
}

test "OpenAI 兼容的格式" {
    expect read_openai(
        "{\"choices\":[{\"message\":{\"content\":\"嗨\"},\"finish_reason\":\"stop\"}]}",
    ) == ok("嗨")
    expect read_openai("{\"choices\":[]}").is_err()
}
```

- 两根线都 `give` 了 `Model@1`，**运行时只织入其中一根**，由用户选的服务决定。
- Anthropic 的请求不要带 `temperature`、`top_p`、`top_k`，会被拒绝（400）。
- 服务返回 429 或 5xx 时可以等一会儿再试。最多试几次，每次之间 `wait 5s`，不要无限重试。

## 4　让模型按格式回答

在 `system` 里写清楚要什么 JSON，把回答直接解码成自己的类型。解码失败时，把错误发回给模型再要一次。

```x
use std.json
use std.text

/// 模型排出来的计划。
record Plan {
    title: String len 1..=100
    steps: List[String] len 1..=20
}

const plan_rule = "只回答一个 JSON 对象：{\"title\": 标题, \"steps\": [步骤]}。不要写别的字。"

/// 取出 JSON。模型有时会在外面包一层 Markdown 代码块。
fn read_plan(reply: String) -> Result[Plan, json.JsonErr] {
    var body = reply.trim()
    if body.starts_with("```") {
        const rows = text.lines(body)
        var inner: List[String] = []
        for i in 1..rows.len() {
            if not rows[i].starts_with("```") {
                inner.push(rows[i])
            }
        }
        set body = text.join(parts: inner, sep: "\n")
    }
    return json.decode[Plan](body)
}

fn ask_again(problem: json.JsonErr) -> String {
    return "上一次的回答不对：\{problem}。\{plan_rule}"
}
```

## 5　对外提供网页

线 `give` 一个 `net.Handler@1`，`x.pack` 用 `listen` 把端口接过来。只给本机用就写 `127.0.0.1`。

```pack board/x.pack
pack board @0.1.0
listen "127.0.0.1:8080" to Web.page
```

```x board/web.x
use std.net
use std.text

/// 留言板的网页。
strand Web @1 {
    /// 网页服务。
    give page: net.Handler@1
    keep notes: List[String] = []

    weave {
        provide page = self
    }

    fn handle(req: net.Request) -> net.Response {
        if req.path() == "/notes" and req.method == net.Method.post {
            notes.push(copy(req.text()))
            return net.Response.empty(204)
        }
        if req.path() == "/" {
            return html(notes)
        }
        return net.Response.empty(404)
    }
}

fn html(items: List[String]) -> net.Response {
    const rows = text.join(parts: items.map(|n| "<li>\{escape(n)}</li>"), sep: "")
    const page_text = "<!doctype html><meta charset=utf-8><ul>\{rows}</ul>"
    return net.Response {
        status: 200,
        headers: [net.Header { name: "content-type", value: "text/html; charset=utf-8" }],
        body: page_text.bytes(),
    }
}

/// 别人写的内容放进网页之前要转义。
fn escape(s: String) -> String {
    const a = text.replace(s: s, old: "&", new: "&amp;")
    const b = text.replace(s: a, old: "<", new: "&lt;")
    return text.replace(s: b, old: ">", new: "&gt;")
}
```

```x board/web_test.x
use std.net

test "留言以后能看到" {
    const w = weave Web
    const sent = w.page.handle(
        net.Request.post(url: "/notes", body: "<你好>", content_type: "text/plain"),
    )
    expect sent.status == 204
    const seen = w.page.handle(net.Request.get("/"))
    expect seen.text().contains("<li>&lt;你好&gt;</li>")
    expect w.page.handle(net.Request.get("/x")).status == 404
}
```

- 入站请求的 `url` 是路径加查询，例如 `/w?city=beijing`；`req.path()` 只取路径，查询要自己 `split`。
- 一个请求就是一次 `handle` 调用。`handle` 里不能换线（见 `apps.md`）。
