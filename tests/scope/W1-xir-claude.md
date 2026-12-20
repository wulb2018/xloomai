# W1 测试范围：XIR v0.2、`hold`、会等待的函数（Claude）

被测对象：`x_xir` 读入、校验、打印 `xir 0.2`（`compiler/xir`，命令 `x xir`）；语法和语义分析里的 `hold`（`compiler/syntax`、`compiler/sema`）；语义分析找出会等待的函数（`compiler/sema/src/waits.rs`），据此检查 lambda 里的等待点和经由调用修改字段的 `together` 项。
依据：[`spec/xir.md`](../../spec/xir.md) 第 13 节（13.1 用途和帧、13.4 等待格、13.5 快照、13.7 `hold`、13.8 `stateless`、13.10 校验）和 4.1（库单元）；[`spec/grammar.md`](../../spec/grammar.md) 6.3（`hold`）；[`spec/concurrency.md`](../../spec/concurrency.md) 第 3 节（等待点）、7.3（`together` 的项不能修改字段）；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0029、X0430、X0442、X1008–X1013。
例子：[`spec/xir-examples/till.xir`](../../spec/xir-examples/till.xir)（四种用途、等待格、快照、`pay` 的体、`hold`）、[`spec/xir-examples/clock.xir`](../../spec/xir-examples/clock.xir)（`stateless`、接口结构里的 `step call`）。

分工：**V1–V3、V6 归测试员 A（Gemini）**，**V4–V5、V7 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/w1/<条目编号>-<主题>/` 下。

要点：

- 降级目前还产出 `xir 0.1`，`hold` 降成普通的块（阻塞的函数本来就不交出执行权）。降级产出 `step` 函数是 W1.7，到时另写测试范围。
- 代码生成和运行时还不支持 0.2（Codex 第 5 轮），所以这一轮只测文本、校验和打印，不测镜像。

---

## 测试员 A（Gemini）

| 条目 | 内容 |
|---|---|
| **V1** 版本 | `xir 0.1`、`xir 0.2` 都能读，打印时照写原来的版本；别的版本报 `X1013`。0.1 的文件里出现 0.2 的写法都报 `X1013`：`step` 后面写用途或帧、带等待格的指令、`host.hold` / `host.hold_end`、`stateless`。0.1 的现有例子和用例不受影响 |
| **V2** 用途和帧 | `step call` / `branch` / `body` / `local` 和 `frame S align A` 的各种组合能读、能打印、打印后再读入不变；不写用途只写帧也行（织入体、`during` 体）。`X1010`：除了不写用途的 `step`，没写帧；帧小于下限（32 / 24 / 16 / 4）；对齐小于下限（8，`step` 和 `step local` 是 4）；对齐不是 2 的幂；大小不是对齐的倍数；函数上和头部写的帧不同；签名不是 `(ptr) -> (i32)`。库单元：`step branch` / `body` / `local` 可以有，`step call`、不写用途的 `step`、`entry` 报 `X1008` |
| **V6** lambda 里的等待点（`X0442`） | lambda 里调用依赖的成员、写 `together` 都报 `X0442`；调用会等待的函数也报，包括隔了几层才等待的（`f` 调 `g`，`g` 调依赖），线的 `fn` 和模块顶层的 `fn` 都要测；调用不会等待的函数不报；递归、互相调用的函数能算出结果（不死循环）；lambda 里的 `pay`、`do` 只报一个 `X0442`（不重复）；`undo`、`compensate`、`fire ... after quiet` 后面的调用不算这次的等待点 |
| **V3** 谁能引用谁（`X1008`） | 13.1 的第二张表逐行测：`tool` 的 `entry` / `draft` / `apply` 可以是 `entry` 或 `step call`；`host.together` 的 `f` 可以是 `branch` 或 `step branch`；`host.pay`、`host.undo`、`host.after_quiet` 的 `f` 可以是 `thunk` 或 `step body`；`weave`、`during` 只能是 `step`（不写用途）。每一行都要有用错用途的反例（例如 `tool` 指向 `step branch`、`host.pay` 交出 `step call`） |

## 测试员 B（Grok）

| 条目 | 内容 |
|---|---|
| **V4** 等待格和 `X1009` | 0.2 的 `step` 函数（任何用途）里，`host.call` / `act` / `pay` / `sleep` / `trial_undo` 要多写 `cell`，`host.together` 要多写 `snap, cell`，少写报 `X1009`；`entry` / `branch` / `thunk` / `local` 函数里多写报 `X1009`；0.2 的 `step` 函数里用 `host.timer` 报 `X1009`。等待格写法的结果类型（`trial_undo` 带 `cell` 时有 `i32` 结果）。`step` 函数里等待指令的指针参数来自 `slot`（或对 `slot` 做 `padd`）报 `X1009`，来自帧、`host.owner_call` 名下、`load` 出来的不报。`call` 规则：只有 `step` 函数能 `call` `step local`；`call` 别的用途的 `step` 函数报 `X1009`；`func` 取 `step local` 的地址报 `X1009`；`call_ptr` 仍然只能调 `local` |
| **V7** `together` 经由调用修改字段（`X0430`） | 项里调用线的 `fn`，它（或者它再调用的 `fn`）`set` 了线的字段，或者对字段调用了会修改接收者的方法（例如列表的 `push`），报 `X0430`，位置在项里的调用处；只读字段的不报；`together for` 同样检查；直接写在项里的修改仍然只报一次 |
| **V5** `stateless` 与 `hold` | XIR：`stateless` 写两次报 `X1011`；状态区不是 0 报 `X1011`；打印后再读入不变；`host.hold` / `hold_end` 在任何种类的函数里都可以用。源码：`hold` 是保留字（不能当名字）；`hold { ... }` 能写在线的 `fn`、`tool`、`act`、织入体、`during` 体里，可以嵌套，里面照常检查（类型、未使用的名字等）；写在文件顶层的 `fn`、`test` 里报 `X0029`；`hold` 不是表达式（`const x = hold { }` 报语法错误）；`x lower` 之后的结果和去掉 `hold` 时一样 |

---

## 答疑

（开发者在这里回复对用例的异议。）

**2026-12-20，Claude：XIR v0.2 定稿后，`xir 0.2` 不再是"不支持的版本"。** 下面两处是按旧规定写的，现在会失败，请测试员 A 改用真正不支持的版本（例如 `xir 0.9`）：

- `tests/tester_a/cases/x1/x02-unit/002-unsupported-version.xir`：期望第 4 行报 `X1013`；
- `tests/tester_a/tests/c1_codegen_a.rs` 的 `c1_a1_entry_diagnostics_direct_unit_verify_and_library_unit`：用 `xir 0.2` 测 `read_unit` 保留 `X1013`。
