# X 语言规范 · 网络

版本：v0.1 草案（2026-12-21，排期 N1）。依据 [design/network.md](../../design/network.md) v0.4；并发规则见 [concurrency.md](concurrency.md)。第 3、4 节的 `x.pack` 写法由 Codex 的清单解析器读入，第 5 节由宿主实现（[需求单 023](../../coord/023-claude-to-codex-n1-net.md)）。2026-12-21 第二批：第 3、4 节的检查和降级已实现，补充了根包、依赖的编译、单文件程序、诊断报在哪里。示例见 [examples/weather](examples/weather/)。2026-12-22（排期 I2）：增加 3.1 宿主保管的 key，和 `Request` 的三个方法（需求单 046）。

第一版只做 **HTTP 的出站和入站**。原始的 TCP 连接、UDP、WebSocket、流式的结果以后再做（第 7 节）。

---

## 1　要点

- **网络是一种依赖。** 线要联网就 `need` 标准库的接口 `net.Http`，由宿主提供。所以测试时换一根假的线就不联网，拆出时宿主知道要关哪些连接。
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

  按 URL 里的主机和端口比较，没写端口时 `https` 是 443、`http` 是 80；主机名不分大小写；IP 地址按写出的文本比较。只支持 `http`、`https`。模式写错（空的、带路径、端口不是数字）报 X0150。
- **依赖的线跟着根包编译**：`x build`、`x lower` 一个根包时，它直接、间接依赖的包里的线也编译成镜像（连同工具说明），范围是根包授予的。所以依赖的线要从根包编译，单独编译依赖时它是根包，用的是它自己写的范围。
- **检查**：一根线 `need` 了 `net.Http`，它所在的包却没有得到任何网络范围，报 X0480。根包的线报在 `need` 这一行，提示写 `allow net`；依赖的线要根包来改，报在根包 `x.pack` 里引入它的那行 `depend`（间接依赖报在经过的直接依赖那行），提示写 `allow net "..." for 包名`，并列出这个依赖自己请求的范围。
- **单文件程序**（不在包里的 `.x`）没有网络权限：`need net.Http` 报 X0480，提示建 `x.pack`。这是定下来的规定（2026-12-21 确认）：如果单文件能联网，放进包里以后没写 `allow net` 反而报错；联网的程序都应当在 `x.pack` 里写明会连哪里。测试文件里的线不检查（测试不联网，testing.md）。
- **运行时**：线的镜像带着它得到的范围（xir.md 6.4）。宿主的客户端只连接在范围里的地址，不在时返回 `NetErr.denied(地址)`。跟随重定向时每一跳都检查。
- 宿主加载**别处编译的镜像**（热加载的插件）时，镜像里的范围只是请求：宿主按自己的策略放行，默认不放行，只能收窄、不能放宽。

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
- **宿主发送以前检查**：包声明了这个 key，宿主放行了，存了这个 key，请求的地址和 key 绑定的一致，而且是 `https`。有一条不满足就不发，返回 `NetErr.denied("key 名字")`。头部里的占位符写坏了（自己拼的，名字不合规定，或者一个头部里有两个），返回 `bad_url`，也不发。编译器不检查 `with_key` 里的名字有没有声明。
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

## 5　宿主的保证（Codex）

- 出站用系统的根证书校验 TLS，线不能自带证书；
- GET、HEAD 自动跟随最多 5 次重定向（每一跳检查权限），`send` 不跟随；
- 回答的正文上限 16 MiB，超过返回 `NetErr.too_large`；
- 拆出一根线时关闭它的全部连接；正在等的请求随这次调用一起取消；
- 测试宿主（testing.md）不提供 `net.Http`：测试要用测试文件里的假线，碰真的网络算失败（`offline`）。

## 6　XIR

线的头部增加三种行（xir.md 6.4）：

```
net "api.example.com:443"
key "model"
listen ":8080" web
```

`net` 行是这根线得到的范围，只出现在 `need` 了 `net.Http` 的线上；没有 `net` 行就没有网络权限。`key` 行是可以用的 key，也只出现在这样的线上。`listen` 行只出现在根包的线上。只有 `xir 0.2` 有这三种行，`--xir 0.1` 降级时不生成（旧版镜像没有网络权限）。

## 7　以后再做

- 原始的 TCP 连接（design/network.md 3.3）、UDP、WebSocket；
- 流式的结果（模型逐字返回、大文件下载）；
- 入站的 HTTPS、宿主统一配证书；
- 工具说明里列出工具会访问的地址（design/network.md 第 5 节）；
- 跨机器的线不在这里，见 [remote.md](remote.md)（N2）。
