# 9　网络和大模型

## 包和权限

要联网，程序必须是一个包，并且在 `x.pack` 里写明能连哪里。不写就连不上，所以看一眼 `x.pack`，就知道一个应用会和谁通信。

```text
pack my_app @0.1.0
allow net "api.example.com:443"
allow key "model"
```

| 写法 | 含义 |
|---|---|
| `allow net "主机:端口"` | 能连的地址。`"*.example.com"` 表示所有子域名，`"*"` 表示任何地址 |
| `allow key "名字"` | 能用哪个 key，内容由宿主保管 |
| `listen "地址" to 线.键` | 把一个端口接到这根线，对外提供网页 |
| `depend 名字 @版本 from path "目录"` | 用另一个包，见[第 13 章](13-packages.md) |

这只是申请，默认全部拒绝。运行时还要放行一次，选项写在线的前面：`xhost --allow-net api.example.com:443 build/线.xs`。

## 发请求，读 JSON

```pack rate/x.pack
pack rate @0.1.0
allow net "api.example.com:443"
```

```x rate/rate.x
use std.json
use std.net

/// 服务返回的内容。
record Reply {
    usd: F64
    updated: Option[String]
}

/// 没查到的原因。
pub choice RateErr {
    /// 服务报错。
    status(code: U16)
}

/// 查汇率。
strand Rate @1 {
    need http: net.Http@1

    /// 一美元现在换多少人民币。
    tool usd() -> Result[F64, net.NetErr | RateErr | json.JsonErr] {
        const r = http.get("https://api.example.com/rate")?
        if not r.is_ok() {
            return err(RateErr.status(code: r.status))
        }
        const reply = json.decode[Reply](r.text())?
        return ok(reply.usd)
    }
}
```

- `need http: net.Http@1` 是网络，由宿主提供。
- `http.get` 失败有很多种原因：连不上、超时、没有权限。网站返回 404 不算失败，要自己看 `r.status`。
- `json.decode[Reply]` 把文字变成 `Reply`。缺字段、类型不对都会得到错误，并说明在哪里。可能没有的字段写成 `Option`。
- 会改变外界的请求用 `fire http.send(...)`，要写 `fire`。
- 默认最多等 30 秒，用 `set req.timeout = 2min` 改。回答最大 16 MiB。
- 网址里的中文、空格、`&` 要转义，用 `std.encode`：

```x
use std.encode

fn search_url(word: String) -> String {
    return "https://api.example.com/search?q=\{encode.percent(word)}"
}
```

宿主可以在运行中收回联网权限。这时新请求会得到 `denied`，正在等待的请求可能得到 `closed`。如果你在发送订单之类的操作后遇到 `closed`，先核对对方是否已经收到，直接重发可能会重复下单。

## 调用大模型

key 不要写在代码里。先在终端里存好，输入时不会显示：

```powershell
xhost key set model --to api.anthropic.com
```

程序里只写 key 的名字，发送时由宿主填上。普通 X 线读不到 key 的内容，但获准的程序仍能使用它向指定服务发请求，可能产生费用。

Windows 沿用系统凭据管理器。Linux 和 WSL 默认组使用 `~/.xloom/keys`，其它组使用 `~/.xloom/groups/<组名>/keys`。文件为明文，依靠用户和文件权限保护。新目录权限为 0700，文件为 0600。新版不读取旧配置目录中的 key，也不会搬动或删除旧文件。升级后请用上面的命令重新保存需要的 key。

```pack ask/x.pack
pack ask @0.1.0
allow net "api.anthropic.com:443"
allow key "model"
```

```x ask/ask.x
use std.json
use std.net
use std.text

record Message {
    role: String
    content: String
}

record Ask {
    model: String
    max_tokens: I64
    messages: List[Message]
}

record Block {
    type: String
    text: Option[String]
}

record Reply {
    content: List[Block]
}

/// 没有回答的原因。
pub choice AskErr {
    /// 服务报错。
    service(code: U16, body: String)
}

/// 问大模型。
strand Asker @1 {
    need http: net.Http@1

    /// 问一个问题，返回回答。
    /// question: 问题
    tool ask(
        question: String len 1..=4000,
    ) -> Result[String, net.NetErr | AskErr | json.JsonErr] uses fire {
        const body = json.encode(Ask {
            model: "claude-opus-5-6",
            max_tokens: 16000,
            messages: [Message { role: "user", content: question }],
        })
        var req = net.Request.post(
            url: "https://api.anthropic.com/v1/messages",
            body: body,
            content_type: "application/json",
        )
        set req.timeout = 10min
        set req = req.with_header(name: "anthropic-version", value: "2026-10-21")
        set req = req.with_key(header: "x-api-key", key: "model")
        const r = fire http.send(req)?
            compensate none
        if not r.is_ok() {
            return err(AskErr.service(code: r.status, body: r.text()))
        }
        return ok(answer(json.decode[Reply](r.text())?))
    }
}

/// 把回答里的文字连起来。
fn answer(reply: Reply) -> String {
    const parts = reply.content.filter(|b| b.type == "text").map(|b| b.text.unwrap_or(""))
    return text.join(parts: parts, sep: "")
}
```

运行：

```powershell
x run ask ask question=用一句话介绍你自己 --allow-net api.anthropic.com:443 --allow-key ask.Asker=model
```

第一个 `ask` 是目录，第二个是工具。忘了放行时，`x run` 会列出还要加哪些选项。

很多服务用的是 OpenAI 兼容的格式，key 放在 `authorization` 里，用 `req.with_bearer("model")`，地址和 JSON 的样子也不同。两种格式的完整写法，见 [skill 的网络一章](../../skills/x-lang/references/network.md)。

## 边收边显示

大模型说完一段话要十几秒。`net.Http` 收完整个回答才返回，界面只能干等。想让字一段一段出来，用 `net.Live`：

```pack talk/x.pack
pack talk @0.1.0
allow net "example.com:443"
```

```x talk/talk.x
use std.net

/// 收一段会慢慢出来的文字。
strand Talk @1 {
    need live: net.Live@1

    var said: String = ""

    /// 开始收，收完才返回。
    tool start() -> Result[Bool, net.NetErr] {
        set said = copy("")
        resource s = live.open(net.Request.get("https://example.com/story"))?
        var reader = net.EventReader.new()
        while true {
            const part = live.next(s.id)? else {
                break
            }
            for e in reader.feed(part) {
                set said = copy("\{said}\{e.data}")
            }
        }
        const success = s.is_ok()
        live.close(s.id)
        return ok(success)
    }

    /// 现在收到哪里了。
    tool partial() -> String {
        return said
    }
}
```

```x talk/talk_test.x
use std.testing

test "一段一段地出来" {
    const web = weave testing.FakeLive
    web.answer(part: "story", chunks: ["data: 从前\n\n", "data: 有座山\n\n"])
    const talk = weave Talk
    expect talk.start() == ok(true)
    expect talk.partial() == "从前有座山"
}
```

- `live.open` 收到状态码就返回，正文还没来。`live.next` 每次等下一块，返回 `none` 就是收完了。
- 等的时候这根线是空闲的，`partial` 照样能调用。界面每 200 毫秒取一次，字就动起来了。
- 大模型的服务大多用一种叫 SSE 的格式：一行 `data:` 加内容，空一行算一个事件。`net.EventReader` 负责拆，一个汉字被切在两块里也不会乱。
- 发 POST 用 `fire live.open_send(req)`，和 `http.send` 一样要写 `compensate`。
- `resource s` 让编译器跟踪这条连接。`s.id` 只能直接传给原来的 `live.next` 和 `live.close`。要在关闭后查看状态，像上面一样先取出 `success`。
- 内置宿主在打开连接的那次调用结束时回收连接。离开 `if` 或循环的花括号不会提前关掉它。需要及时释放就写 `live.close(s.id)`，关闭后不要再用 `s`。

接真的大模型的完整写法，两种服务都有，见 [skill 的网络一章](../../skills/x-lang/references/network.md)第 4 节。

## 对方主动发消息：WebSocket

行情、聊天室这类，连上以后对方随时会发消息过来，用 `net.Socket`：

```pack prices/x.pack
pack prices @0.1.0
allow net "feed.example.com:443"
```

```x prices/prices.x
use std.net

/// 行情。
strand Prices @1 {
    need feed: net.Socket@1
    var last: String = ""

    /// 一直收，对方关了才返回。由宿主启动。
    tool follow() -> Result[Unit, net.NetErr] uses fire {
        resource id = fire feed.connect(net.Request.get("wss://feed.example.com/prices"))?
            compensate none
        fire feed.send(id: id, message: net.Message.text(body: "全部"))?
            compensate none
        while true {
            const got = feed.next(id)? else {
                break
            }
            match got {
                text(body) => {
                    set last = copy(body)
                }
                bytes(_) => {}
            }
        }
        feed.close(id)
        return ok(())
    }

    /// 最新的一条。
    tool latest() -> String {
        return last
    }
}
```

`next` 会一直等下一条，返回 `none` 就是对方关了。所以把它放在常驻的工具里：`x run prices --keep-tool follow --allow-net feed.example.com:443`。

测试里自己写一根假的，给两条消息，然后关掉：

```x prices/prices_test.x
use std.net

/// 假的连接。
strand FakeFeed @1 {
    /// 连接。
    give feed: net.Socket@1
    var given: I64 = 0
    var sent: List[net.Message] = []

    weave {
        provide feed = self
    }

    fn connect(req: net.Request) -> Result[net.SocketId, net.NetErr] uses fire {
        return ok(net.SocketId(1))
    }

    fn next(id: net.SocketId) -> Result[Option[net.Message], net.NetErr] {
        set given = given + 1
        if given > 2 {
            return ok(none)
        }
        return ok(some(net.Message.text(body: "第 \{given} 条")))
    }

    fn send(id: net.SocketId, message: net.Message) -> Result[Unit, net.NetErr] uses fire {
        sent.push(copy(message))
        return ok(())
    }

    fn close(id: net.SocketId) {}

    /// 收到过什么。
    tool received() -> List[net.Message] {
        return sent
    }
}

test "收到两条以后对方关了" {
    const web = weave FakeFeed
    const p = weave Prices
    fire p.follow()?
        compensate none
    expect p.latest() == "第 2 条"
    expect web.received() == [net.Message.text(body: "全部")]
}
```

## 对外提供网页

```pack site/x.pack
pack site @0.1.0
listen "127.0.0.1:8080" to Web.page
```

```x site/web.x
use std.net

/// 一个小网站。
strand Web @1 {
    /// 网页。
    give page: net.Handler@1
    keep visits: I64 = 0

    weave {
        provide page = self
    }

    fn handle(req: net.Request) -> net.Response {
        if req.path() != "/" {
            return net.Response.empty(404)
        }
        set visits = visits + 1
        return net.Response.of_json("{\"visits\": \{visits}}")
    }
}
```

```powershell
x run site
```

`127.0.0.1` 表示只有本机能访问。每来一个请求，调用一次 `handle`。
