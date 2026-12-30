# X 语言规范 · 网络

版本：v0.1 草案（2026-12-21，排期 N1）。依据 [design/network.md](../../design/network.md) v0.4；并发规则见 [concurrency.md](concurrency.md)。第 3、4 节的 `x.pack` 写法由 Codex 的清单解析器读入，第 5 节由宿主实现（[需求单 023](../../coord/023-claude-to-codex-n1-net.md)）。2026-12-21 第二批：第 3、4 节的检查和降级已实现，补充了根包、依赖的编译、单文件程序、诊断报在哪里。示例见 [examples/weather](examples/weather/)。2026-12-22（排期 I2）：增加 3.1 宿主保管的 key，和 `Request` 的三个方法（需求单 046）。

第一版只做 **HTTP 的出站和入站**。2026-12-23 加上边收边读的回答（第 5 节）和 WebSocket（第 6 节），方案见 [design/net-stream.md](../../design/net-stream.md)。原始的 TCP 连接、UDP 和服务端交换见第 9 节：接口已经有了，要由嵌入 X 的宿主逐项放行，`x run` 和 `xhost` 命令行还不能打开。

---

## 1　要点

- **网络是一种依赖。** 线要联网就 `need` 标准库的接口 `net.Http`（或者 `net.Live`、`net.Socket`），由宿主提供。所以测试时换一根假的线就不联网，拆出时宿主知道要关哪些连接。
- **读是普通调用，改变外界的请求要写 `fire`。** `send` 在接口里声明为 `uses fire`，调用处不写 `fire` 报 X0411。
- **能连哪些地址写在 `x.pack` 里。** 根包自己的程序可以 `allow net "*"`；依赖的包默认没有网络权限，要由根包授予。
- **线不监听端口。** 根包的 `x.pack` 用 `listen` 把端口接到一根线的 `net.Handler` 上，宿主持有端口，每个请求变成一次调用；换线时不断开。

## 2　出站

```x
use std.net

/// 查天气。
strand Weather @1 {
    need http: net.Http@1

    /// 查一个城市现在的天气。
    /// city: 城市名
    tool now(city: String) -> Result[String, net.NetErr] {
        const resp = http.get(url: "https://api.example.com/w?city=\{city}")?
        return ok(resp.text())
    }

    /// 下单，返回状态码。
    /// item: 商品
    tool order(item: String) -> Result[U16, net.NetErr] uses fire {
        const r = fire http.send(req: net.Request.post(url: "https://api.example.com/orders", body: item, content_type: "text/plain"))?
            compensate none
        return ok(r.status)
    }
}
```

`std.net` 的接口和类型（源码 `std/x/net.x`）：

| 声明 | 说明 |
|---|---|
| `interface Http @1` | `get(url)`：GET；`read(req)`：只读的请求（GET、HEAD），别的方法返回 `NetErr.not_read`；`send(req)`：会改变外界的请求，`uses fire` |
| `interface Handler @1` | `handle(req: Request) -> Response`：入站（第 4 节） |
| `record Request` | `method`、`url`、`headers`、`body: Bytes`、`timeout: Duration`。`Request.get(url)`、`Request.post(url, body, content_type)` 构造常用的请求，超时是 `default_timeout`（30 秒）。方法 `with_header(name, value)` 设一个头部（已有同名的就换掉），`with_key(header, key)`、`with_bearer(key)` 让宿主填上 key（3.1），都返回新的请求 |
| `record Response` | `status: U16`、`headers`、`body: Bytes`。方法 `text()`、`header(name)`、`is_ok()`；`Response.of_text(body)`、`Response.of_json(body)`、`Response.empty(status)` 构造回答 |
| `record Header` | `name`、`value`。宿主把收到的头部名字统一成小写；`header(name)` 不分大小写 |
| `choice NetErr` | `denied(addr)`（不在权限里；key 不能用时是 `key 名字`，3.1）、`bad_url(reason)`、`dns`、`refused`、`tls`、`timeout`、`closed`、`too_large`、`not_read` |
| `choice Method` | `get`、`head`、`post`、`put`、`patch`、`delete` |

- HTTP 的状态码（404、500）不是失败，在 `Response.status` 里；`NetErr` 只表示没有拿到回答。
- **超时写在请求里**（`Request.timeout`），不用 `within`。超过时返回 `NetErr.timeout`。
- **取 `fire` 的结果**：`const 名字 = fire 调用 compensate ...`（types.md 8.1，N1 起）。`after quiet` 的 `fire` 在静止时才执行，不能这样写（X0031）。
- 调用 `http` 的成员是等待点：等回答时这根线让出，别的调用可以进来（concurrency.md 第 2 节）；所以不能写在 lambda 里（X0442）。这次调用被取消（拆出、`together` 的兄弟失败、预算用完）时，宿主中止这个请求。

**谁提供 `net.Http`。** 和别的接口一样按接口和版本配对：织入的线里有 `give` 了 `net.Http@1` 的（例如一根加缓存的代理线、测试里的假线），就用它；没有时由**宿主自带的客户端**提供。宿主的客户端按调用方这根线得到的权限放行（第 3 节）；经过代理线的请求，按代理线自己的权限。

## 3　权限：`allow net`

`x.pack` 增加一种行（grammar.md 第 8 节）：

```
Allow = "allow" "net" STR [ "for" IDENT ]
```

```
pack weather_app @1.0.0

depend forecast from path "../forecast"

allow net "*"
allow net "api.example.com:443" for forecast
```

- **根包**是命令行给出的包（`x build 目录`、`x check 目录`，或者给出的文件所在的包）；只作为依赖读进来的包不是根包。命令行同时给出了一个包和它的依赖时，两个都算根包，各用自己写的范围。
- **包自己写的 `allow net "模式"`** 是这个包要的网络范围。根包的直接生效；依赖的包写的只是请求，不生效（X0480 的提示里会列出来）。
- **`allow net "模式" for 依赖名`** 只能写在根包里，把这个范围授予那个依赖（直接或间接依赖都可以，名字是依赖图里的包名；不在依赖图里报 X0150）。依赖的包得到的范围就是根包授予它的这些。
- 模式：

  | 模式 | 匹配 |
  |---|---|
  | `"*"` | 任何地址 |
  | `"api.example.com"` | 这个主机，任何端口 |
  | `"api.example.com:443"` | 这个主机的这个端口 |
  | `"*.example.com"`、`"*.example.com:443"` | 子域名（任意层），不含 `example.com` 本身 |

  按 URL 里的主机和端口比较，没写端口时 `https` 是 443、`http` 是 80；主机名不分大小写；IP 地址按写出的文本比较。只支持 `http`、`https`；`ws`、`wss` 按 `http`、`https` 的端口算。模式写错（空的、带路径、端口不是数字）报 X0150。
- **依赖的线跟着根包编译**：`x build`、`x lower` 一个根包时，它直接、间接依赖的包里的线也编译成镜像（连同工具说明），范围是根包授予的。所以依赖的线要从根包编译，单独编译依赖时它是根包，用的是它自己写的范围。
- **检查**：一根线 `need` 了 `net.Http`、`net.Live`、`net.Socket` 或第 9 节的五个接口之一，它所在的包却没有得到任何网络范围，报 X0480。根包的线报在 `need` 这一行，提示写 `allow net`；依赖的线要根包来改，报在根包 `x.pack` 里引入它的那行 `depend`（间接依赖报在经过的直接依赖那行），提示写 `allow net "..." for 包名`，并列出这个依赖自己请求的范围。
- **单文件程序**（不在包里的 `.x`）没有网络权限：`need net.Http` 报 X0480，提示建 `x.pack`。这是定下来的规定（2026-12-21 确认）：如果单文件能联网，放进包里以后没写 `allow net` 反而报错；联网的程序都应当在 `x.pack` 里写明会连哪里。测试文件里的线不检查（测试不联网，testing.md）。
- **运行时**：线的镜像带着它得到的范围（xir.md 6.4）。宿主的客户端只连接在范围里的地址，不在时返回 `NetErr.denied(地址)`。跟随重定向时每一跳都检查。
- 宿主加载**别处编译的镜像**（热加载的插件）时，镜像里的范围只是请求：宿主按自己的策略放行，默认不放行，只能收窄、不能放宽。

**运行期间撤销。** 嵌入式宿主可调用 [`Runtime::revoke_net`](../runtime/OS1-resources.md)，一次收回本实例内置 `Http`、`Live` 和 `Socket` 的全部出站许可。撤销可重复，换线或重新织入也不恢复许可。其他实例、入站监听和自行提供的接口各自独立。该操作不改变外部程序的网络权限。

- 撤销后发起的请求、开流和新连接被拒绝，返回 `NetErr.denied`。已获准但结果尚未确定的操作因撤销而结束时返回 `NetErr.closed`。旧编号的 `next` 和 `send` 返回 `closed`，`close` 仍可重复。
- 已确定的结果仍可交付。交给系统的数据无法追回，调用方不能把 `closed` 当作请求未送达的证明。宿主管理线程可以用 `wait_net_revoked` 等待本地任务和连接释放。超时不会恢复授权，排空也不表示对端已确认。

### 3.1　宿主保管的 key：`allow key`

调用大模型之类的服务，每个请求都要带 key。key 由宿主保管，应用只写“用哪一个”，读不到内容：应用的代码可能是模型写的，会进日志，也会再发给模型。

```
pack chat_app @1.0.0

allow net "api.example.com:443"
allow key "model"
```

```x
use std.net

/// 问模型。
strand Ask @1 {
    need http: net.Http@1

    /// 发一段 JSON，返回回答的正文。
    /// body: 请求的 JSON
    tool ask(body: String) -> Result[String, net.NetErr] uses fire {
        const req = net.Request.post(url: "https://api.example.com/v1/messages", body: body, content_type: "application/json")
        const r = fire http.send(req.with_key(header: "x-api-key", key: "model"))?
            compensate none
        return ok(r.text())
    }
}
```

- **两种写法**：`with_key(header, key)` 把 key 单独放进一个头部；`with_bearer(key)` 生成 `authorization: Bearer 加上 key`，OpenAI 兼容的服务用这一种。只能放在头部里，地址和正文里不能放。
- **声明**：`allow key "名字"` 的规则和 `allow net` 一样。根包自己写的直接生效；授予依赖写 `allow key "名字" for 依赖名`；依赖自己写的只是请求，根包没有授予时，在根包的 `x.pack` 里引入它的那行 `depend` 上报警告 X0483。
- **名字**：1 到 64 个字符，只有小写字母、数字、`-`、`_`，第一个是字母或数字。写错报 X0150。
- **宿主发送以前检查**：包声明了这个 key，宿主放行了，存了这个 key，请求的地址和 key 绑定的一致，而且是 `https`（WebSocket 是 `wss`）。有一条不满足就不发，返回 `NetErr.denied("key 名字")`。头部里的占位符写坏了（自己拼的，名字不合规定，或者一个头部里有两个），返回 `bad_url`，也不发。编译器不检查 `with_key` 里的名字有没有声明。
- **看不到内容**：头部里是一个占位符，宿主在发送时才换成真正的 key。线自己、代理线、日志、测试里的假线看到的都是占位符。回答里如果原样出现了 key，宿主换成星号。重定向到别的地址时不带。
- 占位符的格式是 `\u{1}名字\u{1}`，一个头部里最多一个。示例见 [examples/ask_model](examples/ask_model/)。HTTP 不允许头部里有这个控制字符，所以不会和正常的内容混淆。程序不要自己拼它，用上面两个方法。

## 4　入站：`listen`

```x
use std.net

/// 对外的 HTTP 接口。
strand Api @1 {
    /// 网页服务。
    give web: net.Handler@1
    var hits: I64 = 0

    weave {
        provide web = self
    }

    fn handle(req: net.Request) -> net.Response {
        set hits = hits + 1
        if req.path() == "/hits" {
            return net.Response.of_text(body: "\{hits}")
        }
        return net.Response.empty(status: 404)
    }
}
```

```
// 根包的 x.pack
listen ":8080" to Api.web
```

```
Listen = "listen" STR "to" IDENT "." IDENT
```

- 只有根包的 `listen` 生效；依赖里的 `listen` 行不生效，报警告 X0482（报在根包 `x.pack` 引入它的那行 `depend`）。
- `to 线名.键`：线名在根包里唯一（不唯一、不存在报 X0481），键是它 `give` 的 `net.Handler@1`（不是报 X0481）。同一个地址只能写一次（X0481）。
- 地址写成 `"主机:端口"`，主机可以省略（`":8080"`，所有网卡）。写错报 X0150。部署时宿主的启动参数可以改地址。
- **宿主持有端口**。线生效以后开始接收；每个请求变成一次 `handle` 调用，请求之间按 concurrency.md 第 2 节并发（等待时让出线；没有状态的线多核并行）。`Request.url` 是路径和查询（`/w?city=北京`）。
- **换线不断开**：`Replace` 时端口不关；已经进来的请求在旧版本上做完，新请求进新版本。拆出这根线时关闭端口。
- 排队：每个地址最多 1024 个等着处理的请求，满了直接回 503。`handle` 断线时回 500。
- 第一版不做 HTTPS 的入站：需要时由前面的反向代理处理 TLS。

## 5　边收边读：`net.Live`

只在一次调用内使用连接时，可用 [`resource` 局部绑定](types.md)要求编译器核对来源和关闭状态。下面的 `const` 形式仍可用。两种写法使用相同的连接操作、权限和时限。第 6 节的跨工具订阅会保存普通编号，不适合改用 `resource`。

`http.send` 收完整个回答才返回。大模型的回答要十几秒，想来一点显示一点，用 `net.Live`：

```x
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
        const s = fire live.open_send(req.with_bearer(key: "model"))?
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
        return ok(())
    }

    /// 到现在为止的回答。界面隔一会儿来取一次。
    tool so_far() -> String {
        return shown
    }
}
```

`live.next` 是等待点，等下一块时线让出来，所以 `ask` 还没有结束，界面就能调用 `so_far`。

| 成员 | 说明 |
|---|---|
| `open(req) -> Result[Opened, NetErr]` | GET，收到状态码和头部就返回；别的方法返回 `not_read`。跟随重定向，规则同 `http.read` |
| `open_send(req) -> Result[Opened, NetErr] uses fire` | 会改变外界的请求，收到状态码和头部就返回；不跟随重定向 |
| `next(id) -> Result[Option[Bytes], NetErr]` | 等正文的下一块。`none` 是收完了，之后再调用还是 `none` |
| `close(id)` | 提前关掉。已经关掉的、不认识的编号，什么也不做 |

- `record Opened`：`id: LiveId`、`status: U16`、`headers`，方法 `header(name)`、`is_ok()`。状态码不是 2xx 时照样要用 `next` 读正文，错误的说明通常在里面。
- **连接属于打开它的那次调用。** 那次调用结束（返回、出错、被取消）时宿主关掉它。在这以前，同一根线的别的调用也能用这个编号。别的线拿到编号也用不了，得到 `closed`；`close` 过的、已经随调用关掉的也是 `closed`。
- **线换版本时不交接连接**：旧版本上的调用做完，连接跟着关，新版本自己重新连。
- **时限是“多久没有新内容”**：连上、收到头部、每次 `next` 等下一块，各自最多等 `Request.timeout`，总时间不限。`next` 超时返回 `timeout`，连接还在，可以再等一次。
- `next` 外面的限时（第 6 节末尾的写法，或者 `together` 里别的一项先出错）只取消这一次等待，连接留着，下一次 `next` 接着读，不丢内容。
- **同一个连接同时只能有一个 `next` 在等。** 第二个是程序写错了，断线并说出原因。
- 中途断开时 `next` 返回 `closed`，已经给出的内容不受影响。

**一块在哪里断开没有规律**，可能断在一行、一个汉字的中间。大模型的流式回答是 SSE 格式（一行行的 `data: ...`），用 `EventReader` 拆：

- `EventReader.new()` 建一个，放在 `var` 里；`feed(part)` 喂一块，返回到现在为止收完整的事件 `List[Event]`，没收完的留到下一次。
- `record Event`：`name`（没有写时是 `message`）、`data`（几行 `data` 用换行接起来）、`id`。注释和不认识的行不管，没有 `data` 的不算事件。
- OpenAI 兼容的接口最后一个事件的 `data` 是 `[DONE]`，要自己跳过。

`set shown = copy(...)` 每次复制全部内容，一篇一万字的回答感觉不到。要接几 MB 时，先放进局部的列表，最后用 `text.join` 接起来，再存一次。

## 6　WebSocket：`net.Socket`

连上以后双方随时可以发消息，用在聊天、行情这类对方主动推过来的数据。

```x
use std.net

/// 收行情。
strand Ticker @1 {
    need feed: net.Socket@1

    var last: String = ""
    var line: Option[net.SocketId] = none

    /// 连上，一直收到对方关掉为止。
    tool listen() -> Result[Unit, net.NetErr] uses fire {
        const id = fire feed.connect(net.Request.get("wss://feed.example.com/v1"))?
            compensate none
        set line = some(id)
        while true {
            match feed.next(id)? {
                none => {
                    break
                }
                some(net.Message.text(body)) => {
                    set last = copy(body)
                }
                some(net.Message.bytes(_)) => {}
            }
        }
        return ok(())
    }

    /// 订阅一个代码。
    /// code: 代码
    tool follow(code: String) -> Result[Unit, net.NetErr] uses fire {
        const id = line else {
            return err(net.NetErr.closed)
        }
        fire feed.send(id: id, message: net.Message.text(body: code))?
            compensate none
        return ok(())
    }

    /// 最近的一条。
    tool latest() -> String {
        return last
    }
}
```

| 成员 | 说明 |
|---|---|
| `connect(req) -> Result[SocketId, NetErr] uses fire` | 连上。地址以 `wss://`、`ws://` 开头，别的返回 `bad_url`；方法要是 GET，正文不发；头部、`with_key`、`with_bearer` 照样能用；`timeout` 是最多等多久连上。对方没有答应改用 WebSocket 时是 `refused` |
| `next(id) -> Result[Option[Message], NetErr]` | 等下一条完整的消息，一直等到有为止，要限时见下面。`none` 是对方正常关了，之后再调用还是 `none` |
| `send(id, message) -> Result[Unit, NetErr] uses fire` | 发一条，交给系统以后返回。超过 16 MiB 的返回 `too_large`，没有发出去，连接不断开 |
| `close(id)` | 关掉，规则同 `Live.close` |

- `choice Message`：`text(body: String)`、`bytes(body: Bytes)`。
- 连接属于谁、换版本、编号不对、两个 `next` 同时等，规则同第 5 节。一个 `next` 在等的时候，别的调用可以 `send`；几个 `send` 按先后一条一条发。
- **对方没有声音时**：宿主每 30 秒问一次对方在不在（ping），连着两次没有回答就算断了，`next`、`send` 返回 `closed`。对方的 ping 由宿主回答，程序看不到。
- **怎样算正常关了**：对方道别时没有给代码，或者代码是 1000（做完了）、1001（要走了，例如服务器重启），`next` 是 `none`。别的代码、没有道别就断开的是 `closed`。两种情况下，断开以前收到的消息都先给完。
- **终态与发送**：对方正常关闭后，保留编号上的 `next` 在读完已收消息后重复返回 `none`，这时不能再发消息。异常断开也不能再发。对长度合规的 `send`，宿主确认终态后尚未开始写的请求（包括正在等队列名额的请求）返回 `closed`。已开始写的请求可能成功或报错，成功只说明交给了系统。写端退出不能让发送者一直等回执。主动 `close` 后编号失效，后续 `next` 也返回 `closed`。
- 断开以后要不要重新连，由程序决定。

`next` 没有时限。只想等一会儿时，包一层声明了 `uses pay` 的函数，再用 `within`：

```x
use std.net

/// 收消息，太久没有就说一声。
strand Quiet @1 {
    need feed: net.Socket@1

    var line: Option[net.SocketId] = none

    /// `within` 只能用在 `uses pay` 的函数上，所以包一层。
    fn next_paid(id: net.SocketId) -> Result[Option[net.Message], net.NetErr] uses pay {
        return feed.next(id)
    }

    /// 等一条文字，最多等 5 秒。没有等到时连接还在，下次接着等。
    tool wait_one() -> Result[String, net.NetErr | OverBudget] uses pay {
        const id = line else {
            return err(net.NetErr.closed)
        }
        return match pay next_paid(id) within 5s {
            ok(some(net.Message.text(body))) => ok(body)
            ok(_) => ok("")
            err(OverBudget) => ok("还没有消息")
            err(e) => err(e)
        }
    }
}
```

## 7　宿主的保证（Codex）

- 出站用系统的根证书校验 TLS，线不能自带证书；
- GET、HEAD 自动跟随最多 5 次重定向（每一跳检查权限），`send` 不跟随；
- 回答的正文上限 16 MiB，超过返回 `NetErr.too_large`；
- 拆出一根线时关闭它的全部连接；正在等的请求随这次调用一起取消；
- `Live`、`Socket` 的权限、证书、key、头部的规则和 `Http` 相同；`Live` 的一块最多 64 KiB，总长度不限；回答要是压缩过的，照原样给，宿主也不向对方说能收压缩的；
- 程序读得慢时不能一直攒着：`Live` 在 `next` 时才从网络收；`Socket` 攒着没读的超过 1 MiB 就先不收，正在收的那一条让它收完。一条消息最多 16 MiB，超过时关掉连接，返回 `too_large`；
- 回答和消息里出现 key 时同样换成星号，key 被切在两块里也要认出来（`Live` 的一块末尾像是 key 的开头时，那几个字节留到下一块再给）；
- 一根线同时最多打开 64 个连接（`Live`、`Socket` 合起来），再开时返回 `too_large`；
- 测试宿主（testing.md）不提供 `net.Http`、`net.Live`、`net.Socket`：测试要用假线（`testing.FakeHttp`、`testing.FakeLive`，或者自己写），碰真的网络算失败（`offline`）。

## 8　XIR

线的头部增加三种行（xir.md 6.4）：

```
net "api.example.com:443"
key "model"
listen ":8080" web
```

`net` 行是这根线得到的范围，适用于 Http、Live、Socket 及第 9 节的网络接口。没有 `net` 行就没有网络权限。`key` 行仍只适用于 Http、Live、Socket。`listen` 行只出现在根包的线上。只有 xir 0.2 有这三种行，`--xir 0.1` 降级时不生成（旧版镜像没有网络权限）。

## 9　流、数据报和服务端交换

`std.net` 的 Resolver、Listener、Tcp、Udp 和 Server 均为 @1。声明需要第 3 节的网络范围，包含可选依赖。真实网络操作必须由受信宿主按实际调用方核权。编译和构建不会连网，普通测试只用替身。新接口声明不自动赋予旧宿主任何新能力。见[回环半关闭示例](examples/half_close/loop.x)。

### 9.1　放行范围

- `Endpoint` 的 host 为主机名或数字地址，IPv6 不带方括号，端口独立。拒绝用户信息、路径、控制字符和含混地址。地址模式仍按第 3 节。端口零只允许在宿主另外批准的临时绑定中请求，绑定后再次核对实际地址和端口。不能把通配绑定当作仅本机可见。
- 地址声明是上限。宿主还须按实例、发起线、包、依赖键、授权代、方向和协议独立放行。普通出站许可不允许监听、加入多播或切换到代理。代理和 TLS 配置、服务端身份、证书与私钥由宿主管理。原 `allow key` 只经第 3.1 节使用，不对新接口注入密钥。即使同线有 HTTP 依赖也不能把它的凭据交给原始流。
- `Resolver.resolve` 只返回本次可用的已核准地址，空结果与错误分开。先校验原始目标，再校验解析出的每个候选、实际连接目标与地址族，含 IPv4 映射、作用域和双栈。不能用允许的名字缓存结果绕过后续检查。重连、重定向、代理各跳重新核权，不自动转发跨源凭据。TLS 使用已配置的信任根和目标名称，错误证书必须失败，禁止静默降为明文。
- timeout_ms 为 0 到 60000 的单调等待，零只查询当前状态。所有失败保留 `system.SystemErr`，操作名为 `net.` 加接口小写名、点与成员名。仅有真实系统错误才能填本次原始码。区分策略拒绝、等待超时、取消和真正断开。撤权关闭入口、中止排队、收回未交付对象并唤醒等待者，旧代不得在新代继续交付。资源既受调用内借用约束，也要核对宿主所有者和限额。

### 9.2　监听与 TCP

`Listener.open` 显式申请地址、地址族和 backlog（1 到 1024）。dual 要求实际支持双栈。`accept` 先核对来源，等待过期返回 none。一次性的 AcceptTicket 只对原调用、原代和同一授权下配对的 Tcp 键有效。`Tcp.open(accepted)` 原子取走连接，不能通过猜编号、换线或转交给其它线取得。discard、监听器关闭和撤权释放未消费的票据，已取走的连接按自身生命周期管理。

`Tcp.open(connect)` 按 Route 选择已批准代理和是否要求 TLS。`set_nodelay` 只改变本连接。读容量 1 到 4194304，返回非空 chunk、timeout 或 eof。写入最多 4194304 字节，允许短写，空请求不探测对端。`shutdown(transmit)` 后不能再写，仍可收到回复。`shutdown(receive)` 后不能再接收新数据。不能完成相应半关闭时明确失败，特别是 TLS 不能用裸断开冒充成功。close 幂等并回收剩余两端。

### 9.3　UDP

`Udp.open` 绑定本地端点。`send` 每次核权，一次只发一个数据报，不能拆分重发。`receive` 要求正容量，none 为等待超时，空报文仍为 some。原始来源必须通过策略校验。能证明完整时 integrity 为 whole，已知丢尾为 truncated，仅知道填满缓冲时为 unknown。平台直接报错且无可交付前缀时保留错误码，不能捏造数据或发送人。join 和 leave 需匹配已批准的多播组、地址族和网卡。set_hops 受宿主上限约束。撤权释放成员关系。

### 9.4　服务端

`Server.open` 等待已配置监听端点的一次交换，等待到期报 timed_out。HTTPS 握手、证书选择、来源校验及请求大小限制由宿主完成。request 返回本次有界请求。选择一次响应路径。

- HTTP 用 begin 发送最终状态与头部，随后零到多次 chunk，再 finish 一次。分帧、长度核对及禁止夹带的头部由宿主处理。不能把失败后的重试当成第二次响应。
- WebSocket 只能在响应开始前 upgrade，验证握手、来源以及提议的子协议。升级后 next、send 使用完整 Message。正常结束返回 none，等待到期报 timed_out，异常断开报 closed。发送与终态遵循第 6 节。

错误状态下继续切换协议、重复结束或跨交换编号使用均拒绝。close 终止未完成交换并回收对象，不伪造已经成功的回答。原有 Handler 和 listen 的方式保持有效。

## 10　以后再做

- 用 `x run`、`xhost` 的命令行放行第 9 节的接口。现在只有嵌入式宿主能放行，做法和已验证的范围见 [endpoints.md](../runtime/core/endpoints.md)；
- 工具说明里列出工具会访问的地址（design/network.md 第 5 节）；
- 跨机器的线不在这里，见 [remote.md](remote.md)（N2）。
