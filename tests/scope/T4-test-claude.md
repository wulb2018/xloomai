# T4 测试范围：单元测试的语言侧（Claude）

被测对象：测试里的 `weave 线名`（`compiler/syntax`）；句柄的类型检查、`std.testing`（`compiler/sema`、`std/x/testing.x`）；`x test` 的命令行、工具说明的快照和输出（`compiler/cli/src/test.rs`）；XIR 的 `host.now`、`host.mono`、测试单元（`compiler/xir`）；测试的降级（`compiler/lower/src/testunit.rs`）；用测试宿主运行测试（`compiler/cli/src/test.rs`）。
依据：[`spec/testing.md`](../../spec/testing.md) 第 1–8 节；[`spec/xir.md`](../../spec/xir.md) 7.3、12.1、第 14 节；[`spec/grammar.md`](../../spec/grammar.md) 5.11；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0030、X0470–X0474、X1003、X1008–X1014。

分工：**D1、D3、D4、D5 归测试员 A（Gemini）**，**D2、D6 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/t4/<条目编号>-<主题>/` 下。

要点：

- 2026-12-21 起测试**能运行**：`x test` 降级出测试单元，编译镜像，每个测试启动一个测试宿主 `xtest`（Codex，和 `x` 在同一个目录）。找不到 `xtest`、代码生成不支持时报 `skip`。D6 要 `xtest` 已经构建（`cargo build --workspace`）；测试宿主自己的行为（离线、虚拟时钟、账本、残留检查、值的 JSON 编码）归 Codex 的测试范围，这里只测 `x test` 怎么用它的结果。
- 测试里织入线要在包里（有 `x.pack`）：不在包里的文件各自成为一个模块，测试文件看不到同目录的线（modules.md 第 1 节）。用包用例（tests/README.md）。

---

| 条目 | 归 | 内容 |
|---|---|---|
| **D1** 写法与检查 | 测试员 A | `weave 线名`、`weave 模块.线名` 在 `test` 块里通过，在函数、线、普通文件里报 X0030；`weave` 后面是接口、记录、函数等报 X0470，名字不存在照常报 X0170；`h.工具(参数)` 按工具的签名检查参数和结果（参数类型不符 X0320、少写参数照常报）；`h.键.成员(参数)` 按接口成员检查；`h.不存在`、`h.不存在()` 报 X0471（有相近的名字时给出提示）；`h.键` 当作值、`h.工具` 不调用、`h.键()` 报 X0471；调用返回 `Preview` 的工具得到草稿（见 [T7 范围](T7-fakes-claude.md) FK14–FK17，原来报 X0472）；句柄能存进局部变量、传给测试文件里参数类型写线名的函数；普通文件里把线名当类型仍报 X0325；lambda 里的 `weave`、句柄的工具调用报 X0442；`use std.testing` 在普通文件里报 X0473，在测试文件里通过；`testing.call_json(h: c, name: "工具", args: "...")` 的结果是 `Result[String, testing.ToolErr]`，任何线的句柄都能传给 `testing.Handle`，反过来不行（`testing.Handle` 不能传给写了线名的参数）；`testing.remove(h)` |
| **D2** `x test` | 测试员 B | 不给路径时测试当前目录；给测试文件时测试它所在的目录；`-k` 只列出说明里含这段文字的测试；有检查错误时退出码 2、不运行；未知的选项、`-k` 后面缺文字、`--timeout` 不是正整数时退出码 2；`--json` 每个测试一行、最后一行是 `summary`，JSON 合法，说明里的引号、反斜杠、换行转义正确；**快照**：`--update` 为每根有工具的线写 `模块目录/_snapshots/线名.tools.json`（测试文件里的线、没有工具的线不写），并列出写了哪些文件；文件不存在时跳过；内容相同（包括 CRLF 换行）时不报；改了工具的文档、参数、限制以后报 `SNAP`，列出 `-`、`+` 的行，退出码 1；`--json` 下快照不同输出 `{"snapshot": ..., "status": "differ", "diff": [...]}` |
| **D3** 宿主的时钟（XIR） | 测试员 A | 手写的 `xir 0.2` 单元里 `v = host.now`、`v = host.mono` 读入、校验、打印再读入不变，结果是 `i64`；`xir 0.1` 里写报 X1013；带参数、写成等待格报错 |
| **D4** 测试单元（XIR） | 测试员 A | 以 [`spec/xir-examples/counter_tests.xir`](../../spec/xir-examples/counter_tests.xir) 为底改写：`unit "…" test` 的 `target`、`test`、`expect`/`show` 头部读入、校验、打印再读入不变；`xir 0.1` 里写 `test` 单元报 X1013；普通单元、库单元里写 `target`/`test`/`expect` 头部报 X1011，写六个测试操作报 X1014；`target` 重名、同一块里工具或 `give` 重名、`give` 的接口主版本和单元里声明的不同报 X1011，接口没声明报 X1003；`test` 行指向不存在的函数报 X1003，指向不是 `step call` 的函数报 X1008；`expect` 编号不从 0 连续报 X1011，`show` 偏移没对齐报 X1010，同一个 `expect` 里 `show` 源码重复报 X1011；`host.weave`/`host.tool`/`host.serve` 引用没声明的 `target`、工具、键、成员，`host.expect_fail` 引用不存在的编号报 X1003；测试单元里用 `host.state` 报 X1009、写 `entry` 函数报 X1008 |
| **D5** 测试的降级 | 测试员 A | `x lower 包 --tests --out 目录`（包用例）：每个有测试的模块多出 `模块全名.tests.xir`，测试文件里的线也各成一个单元，全部通过 `x xir`；不写 `--tests`、`--xir 0.1` 时都没有。`target` 块只列测试用到的线、工具和 `give` 键；`test` 行按出现的顺序、`at` 是测试块的位置；顶层的 `and` 拆成几个 `expect`，编号在单元里连续；`show` 规则（testing.md 第 2 节）：比较两边都有，字面量、常量、选择的分支名不显示，同一段源码只有一个；`a == 1 or b > 2` 显示 `a`、`b`；`not (a == 5)` 显示 `a`；不是比较的 `expect f(x)`、`expect ok` 没有 `show`；句柄、函数等不能显示的不显示；`expect` 里的字符串插值、调用、字段按源码写出。检查：`together` 的分支里 `weave`、`testing.remove(h)` 报 X0474；`together` 里调用工具、接口不报 |
| **D6** 运行 | 测试员 B | 包用例里放线和测试文件，`x test`：全部通过时每个测试一行 `PASS 文件:行 说明`、退出码 0；`expect` 不成立时 `FAIL`，下面是 `expect 源码  （位置）` 和每个显示的值 `源码 = JSON`、重跑命令，退出码 1；`--json` 里 `status`、`reason`、`expect.line`/`col`/`source`/`values`、`rerun`、`platform`、`logs`、最后的 `summary`（`pass`/`fail`/`skip` 计数）；缺依赖的线织入后调用工具失败（`reason` 为 `tool`）；`fail(...)` 失败（`fail`）；`testing.remove` 两次不报错；`testing.call_json` 的参数不满足限制得到 `bad_args`、工具名不存在得到 `no_tool`；`together` 里同时调用两次工具；`-k` 只运行选中的；测试里死循环（例如等一个永远不来的结果）时 `--timeout 1` 结束它，`reason` 为 `timeout`；一个测试失败不影响后面的测试 |
| **D7** 有工具的假线（2026-12-22 修的缺陷） | 测试员 A | 测试文件里的线写了 `tool`：`h.工具(...)`、`testing.call_json` 都能用，参数照样检查范围；带 `uses fire` 的也能调用；`--update` 不给它写快照，已有的快照也不因为它报不同；`x build`、`x tools` 的输出里没有它 |

## 答疑

（开发者在这里回复对用例的异议。）
