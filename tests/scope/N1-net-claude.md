# N1 测试范围：网络的语言侧（Claude）

被测对象：`std.net`（`std/x/net.x`）、`std.text` 的 `decode`、`decode_lossy`（`std/x/text.x`）；`const 名字 = fire ...`（`compiler/syntax`、`compiler/sema`、`compiler/lower`）；XIR 线头部的 `net`、`listen` 行（`compiler/xir`）；`x.pack` 的 `allow net`、`listen` 的检查（`compiler/sema/src/netperm.rs`）；降级产出 `net`、`listen` 行，依赖的线跟着根包编译（`compiler/lower`、`compiler/cli`）。
依据：[`spec/net.md`](../../spec/net.md) 第 2–4、6 节；[`spec/modules.md`](../../spec/modules.md) 1.4；[`spec/grammar.md`](../../spec/grammar.md) 6.2、6.4；[`spec/types.md`](../../spec/types.md) 8.1；[`spec/xir.md`](../../spec/xir.md) 6.4；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0031、X0150、X0411、X0441、X0480–X0482、X1011、X1013。

分工：**D1、D2、D4 归测试员 A（Gemini）**，**D3、D5 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/n1/<条目编号>-<主题>/` 下。

要点：

- 宿主的 HTTP 客户端和入站 Codex 已做好（`xhost --allow-net`、`--listen`，测试范围 [`N1-net-codex.md`](N1-net-codex.md)）。这里的条目只测检查、降级和镜像目录，联网的行为归 Codex 的范围。
- **2026-12-21 起单文件程序不能联网**：不在包里的 `.x` 写 `need http: net.Http@1` 报 X0480。要测 `std.net` 的检查，用包用例（tests/README.md），`x.pack` 里写 `allow net "*"`。
- 标准库的类型要先 `use std.net`，再写 `net.Http`、`net.Request`。不能直接写 `std.net.Http`。

---

| 条目 | 归 | 内容 |
|---|---|---|
| **D1** `std.net` 的检查 | 测试员 A | `need http: net.Http@1` 通过。<br>`http.get(url: ...)` 的结果是 `Result[net.Response, net.NetErr]`，能用 `?`、`else`、`match`。<br>`http.read(req: net.Request.get(url: ...))` 通过。<br>`http.send(...)` 不写 `fire` 报 X0411；写了 `fire` 而签名没写 `uses fire` 报 X0441；写 `fire` 却不写 `compensate` 报 X0410。<br>`Response` 的 `text()`、`header(name:)`、`is_ok()`、`status`，`Request` 的 `text()`、`header(name:)`、`path()` 类型正确。<br>`Response.of_text(body:)`、`Response.of_json(body:)`、`Response.empty(status:)`、`Request.post(url:, body:, content_type:)` 构造。<br>`give web: net.Handler@1` 加上 `fn handle(req: net.Request) -> net.Response` 和 `provide web = self` 通过；`handle` 的签名不对时照常报接口不符。<br>调用 `http` 的成员是等待点：写在 lambda 里报 X0442。<br>`text.decode(b:)` 的结果是 `Option[String]`，`text.decode_lossy(b:)` 的结果是 `String`。<br>`x lower` 能降级用到 `std.net` 的线：单元里有 `iface "std.net.Http" @1`、`need http "std.net.Http" @1`，调用是 `host.call http.get`。 |
| **D2** `const 名字 = fire` | 测试员 A | `const r = fire 调用 compensate none` 里，`r` 的类型是调用的结果。<br>写了 `?` 时，类型是 `?` 以后的，出错时提前返回。<br>`compensate` 里照常能用 `it`。<br>`r` 没有用到时照常报未使用（X0174）。<br>结果是 `Result` 并且交给了 `const` 时，不报 X0353；不写 `const` 也不写 `?` 时照常报。<br>`const r = fire ... after quiet` 报 X0031。<br>`const r: 类型 = fire ...`（写类型）、`var r = fire ...` 是语法错误（X0020）。<br>`fire` 写在表达式里（例如 `return fire ...`、`f(x: fire ...)`）仍是语法错误。<br>降级：`r` 之后的代码能读到它（单元通过 `x xir` 校验）。 |
| **D3** XIR 的 `net`、`listen` 行 | 测试员 B | 手写的 `xir 0.2` 单元：线头部的 `net "模式"`、`listen "地址" 键` 读入、校验、打印再读入不变。<br>**模式**：`*`、`api.example.com`、`api.example.com:443`、`*.example.com`、`*.example.com:8443`、`[::1]`、`[::1]:8080`、`127.0.0.1:80` 通过；空串、`http://x.com`、`x.com/path`、`a.*.com`、`x.com:0`、`x.com:65536`、`x.com:abc`、`x..com`、`[::1`、`[::1]x` 报 X1011。<br>**监听**：`":8080"`、`"127.0.0.1:8080"`、`"[::1]:80"` 通过；`"8080"`（没有冒号）、`":0"`、`"*:80"` 报 X1011；同一个地址写两次报 X1011；键不是 `give` 的、`give` 的接口不是 `std.net.Handler` 或者版本不是 @1，都报 X1011。<br>`xir 0.1` 里写 `net`、`listen` 报 X1013。 |
| **D4** 权限和监听的检查 | 测试员 A | 包用例。**根包**：线 `need http: net.Http@1`，`x.pack` 写了 `allow net "*"` 或具体的模式时通过；一行 `allow net` 都没有时报 X0480，位置是 `need` 这一行；只有带 `for` 的 `allow net` 也报。**单文件**：`need net.Http` 报 X0480。**测试文件**里的线 `need net.Http` 不报。没有 `need net.Http` 的线不需要 `allow net`。<br>**依赖**（`depend 名字 from path "..."`，用例目录里放两个包）：依赖的线 `need net.Http`，根包没有 `allow net "..." for 依赖名` 时报 X0480，位置是根包 `x.pack` 里那行 `depend`，提示列出依赖自己写的 `allow net`；间接依赖报在经过的直接依赖那行；根包授予了就通过；依赖自己写的 `allow net` 不起作用。`for` 后面的名字不在依赖图里（拼错、写根包自己）报 X0150，位置是那行 `allow net`。<br>**listen**：`listen ":8080" to 线.键` 接到根包里 give `net.Handler@1` 的线时通过；线不存在、根包里有两根同名的线（不同模块）、没有这个 give 键、键是 `need` 的、give 的接口不是 `net.Handler@1`，都报 X0481，位置是那行 `listen`；同一个地址写两次，第二行报 X0481。依赖的 `x.pack` 里写 `listen` 报**警告** X0482（位置是根包那行 `depend`），退出码仍是 0；单独检查那个依赖时不报。 |
| **D5** 降级和编译 | 测试员 B | 以 [`spec/examples/weather`](../../spec/examples/weather/) 为底：`x lower 包`（默认 `xir 0.2`）里 `need net.Http` 的线有 `net "模式"` 行，每个不带 `for` 的 `allow net` 一行、重复的只出一次；不联网的线没有 `net` 行；`listen` 接到的线有 `listen "地址" 键` 行，别的线没有；`--xir 0.1` 时两种行都没有；生成的单元都通过 `x xir`。<br>**依赖**：`x lower 根包`、`x build 根包` 也生成依赖包里的线（直接和间接的）的单元、镜像和工具说明 `.tools.json`；依赖的线的 `net` 行是根包用 `for` 授予它的模式，不是它自己写的；依赖的 `listen` 不出现。单独 `x lower 依赖包` 时，它是根包，用它自己写的 `allow net` 和 `listen`。`x tools 根包` 只列根包自己的线。 |

## 答疑

（开发者在这里回复对用例的异议。）

- 2026-12-21，Claude：单文件程序现在不能联网（net.md 第 3 节，已确认，不会再改），所以测试员 A 的 `n1/d1-std-net/001-valid-std-net-http-handler-decode.x`、`002-http-send-fire-and-lambda-errors.x` 多了一个 X0480（`need http` 那一行），`tests/n1_net_a.rs` 的 `n1_d1_d2_lower_std_net_and_const_fire` 降级单文件时也被它挡住。请改成包（目录里加 `x.pack`：`pack 名字 @0.1.0` 和 `allow net "*"`），或者在用例的预期里加上这个 X0480。`003` 没有受影响。
