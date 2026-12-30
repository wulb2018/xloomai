# 联网：HTTP、JSON、调用大模型、对外提供网页

目录：1 要点 · 2 发请求 · 3 调用大模型（Anthropic 与 OpenAI 兼容） · 4 边收边显示、WebSocket · 5 让模型按格式回答 · 6 对外提供网页

## 1　要点

- 线写 `need http: net.Http@1`，由宿主提供。**必须是包**，并在 `x.pack` 里写明能连哪里，否则报 X0480。
- 读用 `http.get(url)`、`http.read(req)`；会改变外界的用 `fire http.send(req)`。POST 一律用 `send`，哪怕只是查询。
- 404、500 不是 `err`，要看 `r.status` 或 `r.is_ok()`。`err` 只表示没有拿到回答。
- 默认超时 30 秒（`net.default_timeout`）。**调用大模型要加长**：`var req = ...`，然后 `set req.timeout = 5min`。
- **key 不要写在代码里**，也不要让用户把 key 传给工具。在 `x.pack` 写 `allow key "名字"`，请求上用 `with_key` 或 `with_bearer`，由宿主在发送时填上，程序看不到内容。
- `http` 要收完整个回答才返回，最大 16 MiB。想边收边显示用 `net.Live`，对方会主动推消息过来用 `net.Socket`（第 4 节），权限和 key 的写法一样。
- 宿主可能撤销当前实例的内置出站权限。新请求返回 `denied`，在途请求和旧连接可能返回 `closed`。换线无法恢复权限。请求可能已经送达，涉及写入时先核对结果，避免重复执行。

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

让用户通过 `xhost key set` 录入 key，代码中只使用凭据名称。Windows 使用系统凭据管理器，Linux 和 WSL 的默认组存放在 `~/.xloom/keys`。旧配置目录不会自动迁移，升级后缺少凭据时请提示用户重新保存。不要让模型读取凭据文件内容。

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

网址里的参数不会自动转义。值里可能有空格、中文、`&` 时，用 `encode.percent` 包一层：

```x
use std.encode

fn search_url(word: String, page: I64) -> String {
    return "https://api.example.com/search?q=\{encode.percent(word)}&page=\{page}"
}
```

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
use std.testing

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
    const web = weave testing.FakeHttp
    web.answer(
        part: "/v1/messages",
        res: net.Response.of_json(
            "{\"content\":[{\"type\":\"thinking\",\"thinking\":\"\"},{\"type\":\"text\",\"text\":\"你好\"}],\"stop_reason\":\"end_turn\"}",
        ),
    )
    const m = weave Anthropic
    const r = fire m.model.ask(system: "", messages: [Message { role: "user", content: "在吗" }])
        compensate none
    expect r == ok("你好")
    expect web.requests()[0].header("x-api-key").is_some()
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

## 4　边收边显示

回答要等十几秒时，让字一段一段出来：用 `net.Live` 代替 `net.Http`，收到的一块块交给 `net.EventReader` 拆成事件，边收边存进字段，界面隔一会儿来取一次。

- `live.open(req)?` 发 GET，`fire live.open_send(req)?` 发 POST，收到状态码和头部就返回 `net.Opened`（`id: net.LiveId`、`status`、`headers`，`is_ok()`、`header(name)`）。
- `live.next(s.id)?` 等下一块：`some(bytes)` 是一块，`none` 是收完了。等的时候线让出来，别的工具照常能调用。
- `req.timeout` 是多久没有新内容就算超时，不是总时间，所以不用设得很长。
- 一块可能断在一个汉字中间，**不要自己 `text.decode` 每一块**，交给 `EventReader`。`reader.feed(part)` 返回 `List[net.Event]`，`Event` 有 `name`、`data`、`id`。
- 打开连接的那次调用结束时，连接自动关掉。提前不要了写 `live.close(s.id)`。
- 只在当前调用里使用连接时，可写 `resource s = live.open(req)?` 或 `resource s = fire live.open_send(req)?` 后接补偿。GET 也可以写 `resource s = live.open(req) else |e| { ... }`。`s.id` 只能直接传给同一依赖的 `next` 或 `close`。先取出状态、头或正文再传给别处。需要把错误换成另一种错误时，下面的 `const sent` 和 `else` 仍可用。
- 状态码不是 2xx 时也要用 `next` 把正文读完，错误的说明在里面。

WebSocket 也可以在一次调用内打开、读一条、关闭。`close` 是单独一条语句。当前调用出错返回时，内置宿主会回收连接。不能把 `resource` 存入字段、交给另一个依赖、从 `together` 分支使用或在关闭后再读。

```pack one_message/x.pack
pack one_message @0.1.0
allow net "feed.example.com:443"
```

```x one_message/feed.x
use std.net

/// 读取一条通知。
strand Inbox @1 {
    need feed: net.Socket@1

    /// 读取第一条消息。对端正常关闭时返回 none。
    tool first() -> Result[Option[net.Message], net.NetErr] uses fire {
        resource id = fire feed.connect(net.Request.get("wss://feed.example.com/events"))?
            compensate none
        const message = feed.next(id)?
        feed.close(id)
        return ok(message)
    }
}
```

下面的包可以照抄。两根模型线都 `give` 同一个接口，运行时只织入一根。

```pack talk/x.pack
pack talk @0.1.0
allow net "api.anthropic.com:443"
allow net "api.openai.com:443"
allow key "model"
```

```x talk/model.x
use std.text

/// 模型没有回答完的原因。
pub choice TalkErr {
    /// 连不上，或者中途断了。
    network(reason: String)
    /// 服务报错。
    service(code: U16, body: String)
    /// 回答不完整：太长被截断，或者模型拒绝回答。
    stopped(reason: String)
}

/// 会边想边说的模型。
pub interface Talker @1 {
    /// 回答一次，说完才返回全部内容。
    /// question: 问题
    fn ask(question: String) -> Result[String, TalkErr] uses fire
    /// 这一次说到哪里了。
    fn so_far() -> String
}

/// 把没有成功的回答读完，变成错误。
/// status: 状态码
/// parts: 收到的一块块
pub fn failed(status: U16, parts: List[Bytes]) -> TalkErr {
    return TalkErr.service(code: status, body: text.decode_lossy(Bytes.join(parts)))
}
```

```x talk/anthropic.x
use std.json
use std.net

record Ask {
    model: String
    max_tokens: I64
    stream: Bool
    messages: List[AskMessage]
}

record AskMessage {
    role: String
    content: String
}

/// 只写用得到的字段，别的事件、别的字段不管。
record Step {
    delta: Option[Delta]
}

record Delta {
    text: Option[String]
    stop_reason: Option[String]
}

/// Anthropic 的模型。
strand Anthropic @1 {
    need live: net.Live@1
    /// 模型。
    give talker: Talker@1

    var said: String = ""

    weave {
        provide talker = self
    }

    fn so_far() -> String {
        return said
    }

    fn ask(question: String) -> Result[String, TalkErr] uses fire {
        set said = copy("")
        const body = json.encode(Ask {
            model: "claude-opus-5-6",
            max_tokens: 16000,
            stream: true,
            messages: [AskMessage { role: "user", content: question }],
        })
        var req = net.Request.post(
            url: "https://api.anthropic.com/v1/messages",
            body: body,
            content_type: "application/json",
        )
        set req.timeout = 2min
        set req = req.with_header(name: "anthropic-version", value: "2026-10-21")
        set req = req.with_key(header: "x-api-key", key: "model")
        const sent = fire live.open_send(req)
            compensate none
        const s = sent else |e| {
            return err(TalkErr.network(reason: "\{e}"))
        }
        var reader = net.EventReader.new()
        var raw: List[Bytes] = []
        var why = ""
        while true {
            const got = live.next(s.id) else |e| {
                return err(TalkErr.network(reason: "\{e}"))
            }
            const part = got else {
                break
            }
            if not s.is_ok() {
                raw.push(part)
                continue
            }
            for e in reader.feed(part) {
                if e.name == "error" {
                    return err(TalkErr.service(code: s.status, body: e.data))
                }
                const step = json.decode[Step](e.data).unwrap_or(Step { delta: none })
                const delta = step.delta else {
                    continue
                }
                if e.name == "content_block_delta" {
                    const more = delta.text.unwrap_or("")
                    set said = copy("\{said}\{more}")
                }
                if e.name == "message_delta" {
                    set why = delta.stop_reason.unwrap_or(why)
                }
            }
        }
        if not s.is_ok() {
            return err(failed(status: s.status, parts: raw))
        }
        if why != "end_turn" and why != "stop_sequence" {
            return err(TalkErr.stopped(reason: why))
        }
        return ok(said)
    }
}
```

```x talk/openai.x
use std.json
use std.net

record OpenAiAsk {
    model: String
    stream: Bool
    messages: List[AskMessage]
}

record Chunk {
    choices: List[ChunkChoice]
}

record ChunkChoice {
    delta: ChunkDelta
    finish_reason: Option[String]
}

record ChunkDelta {
    content: Option[String]
}

/// OpenAI 兼容的模型。改网址和模型名就能用别的服务。
strand OpenAi @1 {
    need live: net.Live@1
    /// 模型。
    give talker: Talker@1

    var said: String = ""

    weave {
        provide talker = self
    }

    fn so_far() -> String {
        return said
    }

    fn ask(question: String) -> Result[String, TalkErr] uses fire {
        set said = copy("")
        const body = json.encode(OpenAiAsk {
            model: "填用户指定的模型名",
            stream: true,
            messages: [AskMessage { role: "user", content: question }],
        })
        var req = net.Request.post(
            url: "https://api.openai.com/v1/chat/completions",
            body: body,
            content_type: "application/json",
        )
        set req.timeout = 2min
        const sent = fire live.open_send(req.with_bearer("model"))
            compensate none
        const s = sent else |e| {
            return err(TalkErr.network(reason: "\{e}"))
        }
        var reader = net.EventReader.new()
        var raw: List[Bytes] = []
        var why = ""
        while true {
            const got = live.next(s.id) else |e| {
                return err(TalkErr.network(reason: "\{e}"))
            }
            const part = got else {
                break
            }
            if not s.is_ok() {
                raw.push(part)
                continue
            }
            for e in reader.feed(part) {
                // 最后一个事件是 [DONE]，不是 JSON。
                const chunk = json.decode[Chunk](e.data).unwrap_or(Chunk { choices: [] })
                for c in chunk.choices {
                    const more = c.delta.content.unwrap_or("")
                    set said = copy("\{said}\{more}")
                    set why = c.finish_reason.unwrap_or(why)
                }
            }
        }
        if not s.is_ok() {
            return err(failed(status: s.status, parts: raw))
        }
        if why != "stop" {
            return err(TalkErr.stopped(reason: why))
        }
        return ok(said)
    }
}
```

```x talk/talk.x
/// 问答。
strand Talk @1 {
    need talker: Talker@1

    /// 问一句，说完才返回。等的时候用 `partial` 看说到哪里了。
    /// question: 问题
    tool ask(question: String len 1..=4000) -> Result[String, TalkErr] uses fire {
        const r = fire talker.ask(question)
            compensate none
        return r
    }

    /// 现在说到哪里了。界面每 200 毫秒取一次。
    tool partial() -> String {
        return talker.so_far()
    }
}
```

```x talk/talk_test.x
use std.net
use std.testing

test "Anthropic：一段一段地出来" {
    const web = weave testing.FakeLive
    web.answer(
        part: "/v1/messages",
        chunks: [
            "event: content_block_delta\ndata: {\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"\"}}\n\n",
            "event: content_block_delta\ndata: {\"delta\":{\"type\":\"text_delta\",\"text\":\"你\"}}\n\n",
            "event: ping\ndata: {}\n\nevent: content_block_delta\ndata: {\"delta\":{\"text\":\"好\"}}\n\n",
            "event: message_delta\ndata: {\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
        ],
    )
    weave Anthropic
    const talk = weave Talk
    const r = fire talk.ask("在吗")
        compensate none
    expect r == ok("你好")
    expect talk.partial() == "你好"
}

test "说到一半时能看到" {
    const web = weave testing.FakeLive
    web.answer(
        part: "",
        chunks: [
            "data: {\"choices\":[{\"delta\":{\"content\":\"一\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"二\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
        ],
    )
    web.slow_down(2s)
    weave OpenAi
    const talk = weave Talk
    const both = together {
        whole: fire talk.ask("数数")
            compensate none
        half: look_later(talk)
    }
    expect both.half == "一"
    expect both.whole == ok("一二")
}

fn look_later(talk: Talk) -> String {
    wait 3s
    return talk.partial()
}

test "服务报错时说出原因" {
    const web = weave testing.FakeLive
    web.answer_with(part: "", res: net.Response { status: 429, headers: [], body: "太忙了".bytes() })
    weave OpenAi
    const talk = weave Talk
    const r = fire talk.ask("在吗")
        compensate none
    expect r == err(TalkErr.service(code: 429, body: "太忙了"))
}
```

别的服务一行一个 JSON、不是 SSE 时（回答里没有 `data:`），把收到的 `Bytes` 放进列表，收完再 `text.decode_lossy(Bytes.join(parts))`。

**WebSocket** 用 `need feed: net.Socket@1`：

```pack hotline/x.pack
pack hotline @0.1.0
allow net "feed.example.com:443"
```

```x hotline/hotline.x
use std.net

/// 回答一句就挂断的聊天。
strand Chat @1 {
    need feed: net.Socket@1

    /// 发一句，返回对方的下一条文字。五秒没有消息就是 `OverBudget`。
    /// line: 要说的话
    tool say(line: String) -> Result[Option[String], net.NetErr | OverBudget] uses pay, fire {
        const id = fire feed.connect(net.Request.get("wss://feed.example.com/chat"))?
            compensate none
        fire feed.send(id: id, message: net.Message.text(body: line))?
            compensate none
        const got = pay next_limited(id) within 5s
        feed.close(id)
        return ok(match got? {
            some(text(body)) => some(body)
            some(bytes(_)) => none
            none => none
        })
    }

    /// `next` 自己没有时限，包一层才能写 `pay`。
    fn next_limited(id: net.SocketId) -> Result[Option[net.Message], net.NetErr] uses pay {
        return feed.next(id)
    }
}
```

```x hotline/hotline_test.x
use std.net

/// 假的连接：过一会儿给一条消息。
strand FakeFeed @1 {
    /// 连接。
    give feed: net.Socket@1
    var delay: Duration = 0s
    var sent: List[net.Message] = []

    weave {
        provide feed = self
    }

    fn connect(req: net.Request) -> Result[net.SocketId, net.NetErr] uses fire {
        return ok(net.SocketId(1))
    }

    fn next(id: net.SocketId) -> Result[Option[net.Message], net.NetErr] {
        wait delay
        return ok(some(net.Message.text(body: "在")))
    }

    fn send(id: net.SocketId, message: net.Message) -> Result[Unit, net.NetErr] uses fire {
        sent.push(copy(message))
        return ok(())
    }

    fn close(id: net.SocketId) {}

    /// 每条消息晚多久到。
    tool slow_down(by: Duration) {
        set delay = by
    }

    /// 收到过什么。
    tool received() -> List[net.Message] {
        return sent
    }
}

test "答得快和答得慢" {
    const web = weave FakeFeed
    const chat = weave Chat
    const quick = fire pay chat.say("在吗") within 1min
        compensate none
    expect quick == ok(some("在"))
    expect web.received() == [net.Message.text(body: "在吗")]
    web.slow_down(10s)
    const slow = fire pay chat.say("在吗") within 1min
        compensate none
    expect slow.is_err()
}
```

- `connect` 得到 `net.SocketId`；`next(id)` 一直等下一条，`none` 是对方关了；消息是 `net.Message.text(body)` 或 `net.Message.bytes(body)`；`close(id)` 挂断。
- 要一直收，写一个循环 `next` 的工具，用 `--keep-tool` 让它常驻，把最新的消息存进字段给别的工具看。
- 超时以后连接还在，可以接着 `next`。
- 没有现成的假线，照上面的 `FakeFeed` 写一根，四个成员都要有。要模拟对方挂断，让 `next` 返回 `ok(none)`。

## 5　让模型按格式回答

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

## 6　对外提供网页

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

- 入站请求的 `url` 是路径加查询，例如 `/w?city=beijing`；`req.path()` 只取路径。查询自己拆，值用 `encode.from_percent` 还原：

```x
use std.encode

/// 取查询里的一个值，例如 `/w?city=beijing` 的 `city`。
fn query(url: String, name: String) -> Option[String] {
    const rest = url.split("?").get(1)?
    for pair in rest.split("&") {
        const parts = pair.split("=")
        if parts.first() == some(name) {
            return some(encode.from_percent(parts.get(1).unwrap_or("")).unwrap_or(""))
        }
    }
    return none
}
```

- 端口写在 `x.pack` 里，启动时用 `--listen 原地址=新地址` 换。宿主不处理 HTTPS，放到公网要在前面加反向代理。
- 一个请求就是一次 `handle` 调用。`handle` 里不能换线（见 `apps.md`）。
