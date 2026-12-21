# T4 测试范围：单元测试的语言侧（Claude）

被测对象：测试里的 `weave 线名`（`compiler/syntax`）；句柄的类型检查、`std.testing`（`compiler/sema`、`std/x/testing.x`）；`x test` 的命令行、工具说明的快照和输出（`compiler/cli/src/test.rs`）；XIR 的 `host.now`、`host.mono`（`compiler/xir`）。
依据：[`spec/testing.md`](../../spec/testing.md) 第 1–4、6 节；[`spec/xir.md`](../../spec/xir.md) 7.3；[`spec/grammar.md`](../../spec/grammar.md) 5.11；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0030、X0470–X0473、X1013。

分工：**D1、D3 归测试员 A（Gemini）**，**D2 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/t4/<条目编号>-<主题>/` 下。

要点：

- 测试**还不能运行**：测试单元（xir.md 第 14 节）在等 Codex 评审（[需求单 022](../../../coord/022-claude-to-codex-t4-test-host.md)），`x test` 现在把每个测试报成 `skip`。运行、`expect` 的值、离线、虚拟时钟、残留检查等评审定稿、测试宿主做好以后另列条目。
- 测试里织入线要在包里（有 `x.pack`）：不在包里的文件各自成为一个模块，测试文件看不到同目录的线（modules.md 第 1 节）。用包用例（tests/README.md）。

---

| 条目 | 归 | 内容 |
|---|---|---|
| **D1** 写法与检查 | 测试员 A | `weave 线名`、`weave 模块.线名` 在 `test` 块里通过，在函数、线、普通文件里报 X0030；`weave` 后面是接口、记录、函数等报 X0470，名字不存在照常报 X0170；`h.工具(参数)` 按工具的签名检查参数和结果（参数类型不符 X0320、少写参数照常报）；`h.键.成员(参数)` 按接口成员检查；`h.不存在`、`h.不存在()` 报 X0471（有相近的名字时给出提示）；`h.键` 当作值、`h.工具` 不调用、`h.键()` 报 X0471；调用返回 `Preview` 的工具报 X0472；句柄能存进局部变量、传给测试文件里参数类型写线名的函数；普通文件里把线名当类型仍报 X0325；lambda 里的 `weave`、句柄的工具调用报 X0442；`use std.testing` 在普通文件里报 X0473，在测试文件里通过；`testing.call_json(h: c, name: "工具", args: "...")` 的结果是 `Result[String, testing.ToolErr]`，任何线的句柄都能传给 `testing.Handle`，反过来不行（`testing.Handle` 不能传给写了线名的参数）；`testing.remove(h)` |
| **D2** `x test` | 测试员 B | 不给路径时测试当前目录；给测试文件时测试它所在的目录；`-k` 只列出说明里含这段文字的测试；有检查错误时退出码 2、不运行；未知的选项、`-k` 后面缺文字、`--timeout` 不是正整数时退出码 2；`--json` 每个测试一行、最后一行是 `summary`，JSON 合法，说明里的引号、反斜杠、换行转义正确；**快照**：`--update` 为每根有工具的线写 `模块目录/_snapshots/线名.tools.json`（测试文件里的线、没有工具的线不写），并列出写了哪些文件；文件不存在时跳过；内容相同（包括 CRLF 换行）时不报；改了工具的文档、参数、限制以后报 `SNAP`，列出 `-`、`+` 的行，退出码 1；`--json` 下快照不同输出 `{"snapshot": ..., "status": "differ", "diff": [...]}` |
| **D3** 宿主的时钟（XIR） | 测试员 A | 手写的 `xir 0.2` 单元里 `v = host.now`、`v = host.mono` 读入、校验、打印再读入不变，结果是 `i64`；`xir 0.1` 里写报 X1013；带参数、写成等待格报错 |

## 答疑

（开发者在这里回复对用例的异议。）
