# N3 边收边读和 WebSocket（语言侧）的测试范围

规范：[net.md](../../spec/net.md) 第 3 节、3.1、第 5–8 节，[std.md](../../spec/std.md) 第 7 节，[testing.md](../../spec/testing.md) 3.1，[xir.md](../../spec/xir.md) 6.4。

都归测试员 A。**这一份不测真的连接**：宿主收发、断开、超时、换版本归 Codex 的 N3 范围，做完以后他另写。这里都用 `x check`、`x lower`、`x xir`、`x test` 测，不联网。

| 编号 | 范围和判定 |
|---|---|
| SL1 | 权限（X0480）：`need` 了 `net.Live` 或 `net.Socket`，单文件、包里没有 `allow net`、依赖的包没有得到授予，三种都报，说明里写的是实际的那个接口名；写了 `allow net` 就通过。一根线同时要 `Http` 和 `Live` 时，每个 `need` 各报一条 |
| SL2 | 头部：`x lower` 里，要 `Live` 或 `Socket` 的线有 `net`、`key` 行，和要 `Http` 的一样；三个都不要的线没有。依赖的包只得到用 `for` 授予它的 |
| SL3 | XIR：`key` 行用在 `need "std.net.Live" @1`、`need "std.net.Socket" @1` 的线上通过，用在别的线上报 X1011；打印后再读入不变 |
| SL4 | `net.Http@1`、`net.Handler@1` 的指纹没有变：以前编译的镜像照常能和新编译的配对 |
| SL5 | `EventReader`：换行是 `\n`、`\r\n`、`\r` 的都对，`\r\n` 被切在两块里也对；一块断在一个汉字中间；一块里有几个事件；一个事件分在很多块里，每块一个字节；开头的 BOM |
| SL6 | `EventReader` 的字段：`event`、`data`、`id`；几行 `data` 用换行接起来；冒号后面只去掉一个空格；没有冒号的行；以 `:` 开头的注释；不认识的字段不管；没有 `data` 的事件不出；没有 `event` 时名字是 `message`；`id` 留到后面的事件；最后没有空行的半个事件不出 |
| SL7 | `testing.FakeLive`：每种准备方法，一块一块地给，给完是 `none`，再要还是 `none`；`answer_with` 的状态码；`break_off` 给完几块以后是那个错误；`refuse` 在 `open` 就失败；没有准备的网址是 `refused`；`close` 以后再要是 `closed`；没见过的编号是 `closed`；`requests()` 记下方法、网址、头和内容 |
| SL8 | `FakeLive.slow_down`：虚拟时钟走的时间对；一块等得比 `req.timeout` 久是 `timeout`，之后还能接着要；等的时候同一根线别的工具能调用，看得到收了一半的内容 |
| SL9 | 自己写一根 `give feed: net.Socket@1` 的假线测 `Socket`：`connect`、`next`、`send`、`close` 的类型和效应对；`connect`、`send` 不写 `fire`、`compensate` 时报错，`next`、`close` 不用写 |
| SL10 | 编号不能混用：`LiveId`、`SocketId`、`I64` 互相当作对方用时报 X0320 |
| SL11 | 提示：`WebSocket(...)`、`EventSource(...)`、`net.stream`、`net.connect` 报错时，提示说出该写哪个依赖 |
| SL12 | 手册第 9 篇、`skills/x-lang` 网络一章第 4 节、`spec/examples/live_chat` 的代码照抄能通过检查和测试 |

## 已知的限制

- `net.Socket` 没有现成的假线。
- `FakeLive` 不模拟“打开它的那次调用结束时自动关”。
- `EventReader` 不处理 `retry`，断了以后重连由程序自己写。

## 开发者已经跑过的检查

- `compiler/cli/tests/std/live_test.x`（`cargo test -p x --test std` 会跑）：SL5–SL8 的主要情况。
- 手册、技能、示例里的代码都用 `x test` 跑过。

## 答疑

（开发者在这里回复对用例的异议。）
