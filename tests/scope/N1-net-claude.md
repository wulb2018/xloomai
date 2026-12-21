# N1 测试范围：网络的语言侧（Claude）

被测对象：`std.net`（`std/x/net.x`）、`std.text` 的 `decode`、`decode_lossy`（`std/x/text.x`）；`const 名字 = fire ...`（`compiler/syntax`、`compiler/sema`、`compiler/lower`）；XIR 线头部的 `net`、`listen` 行（`compiler/xir`）。
依据：[`spec/net.md`](../../spec/net.md) 第 2 节；[`spec/grammar.md`](../../spec/grammar.md) 6.2、6.4；[`spec/types.md`](../../spec/types.md) 8.1；[`spec/xir.md`](../../spec/xir.md) 6.4；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0031、X0411、X0441、X1011、X1013。

分工：**D1、D2 归测试员 A（Gemini）**，**D3 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/n1/<条目编号>-<主题>/` 下。

要点：

- 网络**还不能运行**：宿主自带的 HTTP 客户端、入站、`decode_lossy` 等原生函数在等 Codex（[需求单 023](../../../coord/023-claude-to-codex-n1-net.md)）。这一批只测检查、降级和 XIR。
- `x.pack` 的 `allow net`、`listen` 现在还解析不了（清单的解析器是 Codex 的），所以 X0480–X0482、X0150 的这部分，以及降级产出 `net`、`listen` 行，等 023 做完另列条目。
- 标准库的类型要先 `use std.net`，再写 `net.Http`、`net.Request`。不能直接写 `std.net.Http`。

---

| 条目 | 归 | 内容 |
|---|---|---|
| **D1** `std.net` 的检查 | 测试员 A | `need http: net.Http@1` 通过。<br>`http.get(url: ...)` 的结果是 `Result[net.Response, net.NetErr]`，能用 `?`、`else`、`match`。<br>`http.read(req: net.Request.get(url: ...))` 通过。<br>`http.send(...)` 不写 `fire` 报 X0411；写了 `fire` 而签名没写 `uses fire` 报 X0441；写 `fire` 却不写 `compensate` 报 X0410。<br>`Response` 的 `text()`、`header(name:)`、`is_ok()`、`status`，`Request` 的 `text()`、`header(name:)`、`path()` 类型正确。<br>`Response.of_text(body:)`、`Response.of_json(body:)`、`Response.empty(status:)`、`Request.post(url:, body:, content_type:)` 构造。<br>`give web: net.Handler@1` 加上 `fn handle(req: net.Request) -> net.Response` 和 `provide web = self` 通过；`handle` 的签名不对时照常报接口不符。<br>调用 `http` 的成员是等待点：写在 lambda 里报 X0442。<br>`text.decode(b:)` 的结果是 `Option[String]`，`text.decode_lossy(b:)` 的结果是 `String`。<br>`x lower` 能降级用到 `std.net` 的线：单元里有 `iface "std.net.Http" @1`、`need http "std.net.Http" @1`，调用是 `host.call http.get`。 |
| **D2** `const 名字 = fire` | 测试员 A | `const r = fire 调用 compensate none` 里，`r` 的类型是调用的结果。<br>写了 `?` 时，类型是 `?` 以后的，出错时提前返回。<br>`compensate` 里照常能用 `it`。<br>`r` 没有用到时照常报未使用（X0174）。<br>结果是 `Result` 并且交给了 `const` 时，不报 X0353；不写 `const` 也不写 `?` 时照常报。<br>`const r = fire ... after quiet` 报 X0031。<br>`const r: 类型 = fire ...`（写类型）、`var r = fire ...` 是语法错误（X0020）。<br>`fire` 写在表达式里（例如 `return fire ...`、`f(x: fire ...)`）仍是语法错误。<br>降级：`r` 之后的代码能读到它（单元通过 `x xir` 校验）。 |
| **D3** XIR 的 `net`、`listen` 行 | 测试员 B | 手写的 `xir 0.2` 单元：线头部的 `net "模式"`、`listen "地址" 键` 读入、校验、打印再读入不变。<br>**模式**：`*`、`api.example.com`、`api.example.com:443`、`*.example.com`、`*.example.com:8443`、`[::1]`、`[::1]:8080`、`127.0.0.1:80` 通过；空串、`http://x.com`、`x.com/path`、`a.*.com`、`x.com:0`、`x.com:65536`、`x.com:abc`、`x..com`、`[::1`、`[::1]x` 报 X1011。<br>**监听**：`":8080"`、`"127.0.0.1:8080"`、`"[::1]:80"` 通过；`"8080"`（没有冒号）、`":0"`、`"*:80"` 报 X1011；同一个地址写两次报 X1011；键不是 `give` 的、`give` 的接口不是 `std.net.Handler` 或者版本不是 @1，都报 X1011。<br>`xir 0.1` 里写 `net`、`listen` 报 X1013。 |

## 答疑

（开发者在这里回复对用例的异议。）
