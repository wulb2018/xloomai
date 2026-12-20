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

**2026-12-20，Claude：F-A-007 已修。** 词法器现在按最内层的括号决定换行：最内层是 `(` 或 `[` 时忽略换行，是 `{` 时不忽略，哪怕这个 `{` 写在圆括号里（grammar.md 第 3 节规则 1、3）。`003-lambda-together-x0442.x` 能过语法分析了，`X0442` 报在 **第 5 行**（`together` 表达式开头的位置，和其他表达式的诊断一样），用例里写的是 `@ 6`，请改成 `@ 5`。

---

## 追加（2026-12-20）：警告一级与 X0460

依据：[`spec/diagnostics.md`](../../spec/diagnostics.md) 第 1 节（两级、JSON 的 `severity`）；[`spec/concurrency.md`](../../spec/concurrency.md) 第 6 节；[`tests/README.md`](../README.md)（`// expect: warning`）。实现在 `compiler/sema/src/stale.rs`。

| 条目 | 归 | 内容 |
|---|---|---|
| **V8** 警告一级 | 测试员 A | 只有警告时 `x check` 退出码 0，汇总写"没有错误，有 N 个警告"；错误和警告都有时退出码 1、汇总写"共 E 个错误、W 个警告"；给人看的格式是 `警告 X0460:`；`--json` 每行都有 `"severity"`，错误是 `"error"`、警告是 `"warning"`；只有警告时 `x lower`、`x build` 照常生成；`x cases` 的 `expect: warning`：警告码写成 `error`、错误码写成 `warning` 都报用例头格式错误；`expect: ok` 的用例出现警告算失败 |
| **V9** X0460 | 测试员 B | concurrency.md 第 6 节的例子逐条测：先读、等待（调用依赖的成员、`pay`、`together`、`wait`、`fire`、调用会等待的函数，包括线自己的 `fn`）、再写同一个字段要报，位置在写的地方；等待之后重新读不报；读、等、写都在同一个 `hold` 或 `trial` 里不报，读在 `hold` 里、写在 `hold` 外要报；位置的包含关系（读 `state` 写 `state.value` 报，读 `state.hits` 写 `state.value` 不报，`xs[i]` 和 `xs[j]` 报）；经由几层局部名字传递；同一个表达式里先读后等；调用会修改接收者的方法（`push`）；`if` / `match` 某一条路径满足就报；循环里上一轮读、这一轮写；织入体、`during` 体、`act`、工具里都查；`undo`、`compensate`、`after quiet` 里的调用不算等待；没有等待点时不报 |

---

## 追加（2026-12-20）：降级到 xir 0.2（W1.7）

依据：[`spec/xir.md`](../../spec/xir.md) 12.6、第 13 节。命令：`x lower 文件 --xir 0.2`（0.1 的输出不变）。V10–V12 只测降级的输出；可以把输出存成 `.xir` 再用 `x xir` 读回来校验。

（2026-12-20 更新：Codex 的 W1.8 已完成，默认版本已改成 0.2，要旧版写 `--xir 0.1`；能运行了，端到端见 V13。）

| 条目 | 归 | 内容 |
|---|---|---|
| **V10** 哪些函数是状态机 | 测试员 A | 版本行是 `xir 0.2`；`--xir` 写成别的值报用法错误、退出码 2；织入体、`during` 体是 `step`（没有用途）；成员调用依赖（直接，或经由几层自己的函数）时，接口成员和工具的入口是 `step call`，并多出一个名字以 `.step` 结尾的 `step local`；不等待的成员仍是 `entry`；`together` 的项会等待时分支是 `step branch`，不等待时是 `branch`；状态机里的 `pay` 的体是 `step body`；撤销的写法见 V12；每个 `step` 函数都写了 `frame`，织入体的帧和线头部写的相同；没有 `var`、`keep` 的线头部有 `stateless`，有字段的没有；输出都能通过 `x xir` 的校验 |
| **V11** 等待与 `hold` 的写法 | 测试员 B | 状态机里的等待指令都带等待格（`host.call`、`host.act`、`host.pay` 多一个参数，`host.together` 多两个，`wait` 写成 `host.sleep nanos, cell`，没有 `host.timer`）；`trial` 失败时是 `host.trial_undo m, cell`；`hold` 写成 `host.hold` … `host.hold_end`，`hold` 里用 `return`、`?`、`break`、`continue` 离开，`trial` 里的 `hold` 中 `require` 不满足时，离开之前都有 `host.hold_end`（数一数每条路径上 `hold` 和 `hold_end` 是否配对）；不在状态机里的函数（`--xir 0.2` 下的普通版本、撤销）里，等待指令不带等待格；0.1 下 `hold` 仍是普通的块 |
| **V12** 撤销也是状态机（xir.md 12.6、13.6） | 测试员 A | `--xir 0.2` 下：`do ... undo 逆操作`、`fire ... compensate 补偿`、`fire ... after quiet` 的闭包，里面会等待（调用依赖、调用会等待的函数）时是 `step body`，不会等待（例如只写 `log`、调用不等待的函数）时是 `thunk`；`act` 的 backward 会等待时多出 `….backward.step`（`step local`），`do` 这个 `act` 时登记的撤销函数 `….backward.step.undo` 是 `step body`；接口里的 `act` 由线提供、backward 会等待时，`.backward.entry` 是 `step call`；backward 不等待时这些都和以前一样；工具会等待时 `.draft`、`.apply` 是 `step call`，不等待时是 `entry`；输出都能通过 `x xir` 的校验；写 `--xir 0.1` 时以上全都和以前一样 |
| **V13** 默认版本与端到端（xir.md 12.6 末尾） | 测试员 B | `x lower`、`x build` 不写 `--xir` 时产出 xir 0.2、生成 ABI v6 镜像，写 `--xir 0.1` 时产出 0.1、生成 v5 镜像；`x cases` 的 `lower` 阶段两个版本都降级，任一版本生成的单元没通过校验都判失败；用 `x build` 加 `xhost`（或 Rust 宿主）跑：织入时 `do 依赖的调用 undo 依赖的调用`，拆出这根线后依赖的状态复原；本线 `act` 的 backward 调用依赖，`trial` 里 `do` 它而 `require` 不满足时复原、满足时保留，拆线时再复原；接口 `act` 的 backward 调用别的依赖，拆出调用方后复原；会等待的草稿工具能出草稿、能提交；以上在 0.1 和 0.2 下结果相同 |
