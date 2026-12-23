# K2 装插件、拆插件（语言侧）的测试范围

规范：[types.md](../../spec/types.md) 8.8，[grammar.md](../../spec/grammar.md) 6.4，[concurrency.md](../../spec/concurrency.md) 第 3 节，[xir.md](../../spec/xir.md) 7.8，[std.md](../../spec/std.md) 第 8 节。

都归测试员 A。**只测到 `x lower` 和 `x xir`**：真的插入、拆出、归属、放行、拒绝的原因归 Codex 的 K2 范围。宿主做好以前，`x build` 报“未知宿主操作”，这是预期的。

示例是 [`spec/examples/plugins.x`](../../spec/examples/plugins.x) 和 [`spec/xir-examples/plug.xir`](../../spec/xir-examples/plug.xir)。

| 编号 | 范围和判定 |
|---|---|
| PI1 | 写法：一行、几行，`insert` 和 `retire` 混着写，谁在前都行；后面接 `?`、`else`、`match`、`const r = ...`、`return`；结果是 `Result[Unit, upgrade.Refused]`，不处理报 X0353；不写 `use std.upgrade` 也能用；`x fmt` 后不变 |
| PI2 | 后面是 `String`：字面量、插值、变量、函数的结果都行；写成别的类型报 X0320；`retire` 后面写依赖的键报 X0320，提示写全名；没有这个名字报 X0170 |
| PI3 | 不能混写：和 `replace 键`、`replace self` 写在一块里报 X0032，谁在前都一样，一块里只报一次；空的块报 X0020；写了别的词报 X0020 |
| PI4 | 能写在哪里：和换别的线一样。工具、线的 `fn`、`apply`、循环和分支里能写；织入体、`during`、`act`、`draft`、lambda、`together` 的各项、`undo`、`compensate`、`after quiet`、`trial`、`hold`、`pay` 的调用里报 X0442，隔着函数调用也一样；没写 `uses reweave` 报 X0441；文件顶层的函数、测试里报 X0170 |
| PI5 | 等待点：含有它的函数算会等待的函数；前后读写字段的 X0460 和别的等待点一样 |
| PI6 | `upgrade.inserted()` 的类型是 `List[String]`，工具、织入体、普通函数里都能调用，不用签名标记，不是等待点；测试里是空的 |
| PI7 | 降级：每行对应 `host.plug` 方括号里的一项，次序和源码一样，写在 `step` 函数里，带等待格；写在循环里、一个函数里写几处都能通过 `x xir`；`--xir 0.1` 报 X1101，不崩溃 |
| PI8 | XIR：读入再打印不变；`xir 0.1` 里报 X1013；方括号是空的、写了别的词报 X1001；写在 `entry`、`thunk`、`branch` 函数里报 X1009；`texts`、`out`、`cell` 来自 `slot` 报 X1009；参数类型不对报 X1004 |
| PI9 | `x lsp`：`insert`、`retire` 后面的表达式里，转到定义、找引用、改名、补全照常 |
| PI10 | `x run`：`--allow-insert 线全名=目录` 原样交给宿主，可以写几次，写在工具前后都行，后面没有值退出码 2；源码里有 `insert`、又没有给这根线写时，启动时列出 `--allow-insert 线全名=放插件的目录`；只有 `retire` 的不列。要等宿主做好才能真的启动 |

## 开发者已经跑过的检查

`compiler/sema/src/waits.rs`、`compiler/xir/src/lib.rs` 里的单元测试：PI1–PI4、PI8 的主要情况。

## 答疑

**请改几个旧用例。** 以前 `retire`、`insert` 是没有结果的语句，`retire` 后面写依赖的键，都不能编译。用户 2026-12-23 同意改成现在的样子，下面几个用例测的是以前的规则：

| 用例 | 请改成 |
|---|---|
| `tests/tester_a/cases/i2_replace/ro02-mix-errors.x` | 去掉 `c`、`d` 两段和第 17、20 行的期望：它们现在是对的写法 |
| `tests/tester_a/cases/m3/l14-membrane-tool/002-reweave-unsupported.x` | 函数加上 `uses reweave`，结果用 `const` 接住。现在能降级，`xir 0.1` 里仍报 X1101 |
| `tests/tester_a/tests/i2_reweave_a.rs` 的 RW4 | `retire dep`（依赖的键）现在在检查时报 X0320；`retire ghost` 仍报 X0170 |
| `tests/tester_a/tests/m3_lower_a.rs` 的 `l15_cli_lower…` 第 3 段 | `has_reweave.x` 里 `go()` 加上 `uses reweave`，写成 `const r = reweave { insert "a.xs" }` 再 `log("\{r}")`：现在它能降级，要测 X1101 得换一种不支持的写法 |
