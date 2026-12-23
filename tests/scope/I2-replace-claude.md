# I2 测试范围：换掉别的线，语言侧（Claude）

被测对象：`reweave { replace 键 with 路径 }` 的语法（`compiler/syntax`）、检查（`compiler/sema`）、降级（`compiler/lower`）；XIR 的 `host.replace`（`compiler/xir`）；`std/x/upgrade.x`。
依据：[`spec/types.md`](../../spec/types.md) 8.7；[`spec/grammar.md`](../../spec/grammar.md) 6.4；[`spec/concurrency.md`](../../spec/concurrency.md) 第 3 节；[`spec/xir.md`](../../spec/xir.md) 7.7、13.4；[`spec/std.md`](../../spec/std.md) 第 8 节；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0032、X0442、X0444。

都归测试员 A。**只测到 `x lower` 和 `x xir`**：宿主操作由 Codex 实现（需求单 040），完成以前 `x build` 会报不支持，这是预期的。真的换线、退回、宿主拒绝，归 Codex 的范围。

示例是 [`spec/examples/upgrade_other.x`](../../spec/examples/upgrade_other.x) 和 [`spec/xir-examples/replace.xir`](../../spec/xir-examples/replace.xir)。

| 条目 | 内容 |
|---|---|
| **RO1** 写法与类型 | 一行、几行；后面接 `?`、`else`、`match`、`const r = ...`、`return`；结果是 `Result[Unit, upgrade.Refused]`，不处理报 X0353；路径不是 `String` 报 X0320；不写 `use std.upgrade` 也能用；`x fmt` 后不变 |
| **RO2** 不能混写 | 和 `replace self`、`retire`、`insert` 写在一块里报 X0032，不管谁写在前面，一块里只报一次；同一个键写两次报 X0032。只有 `retire`、`insert` 的块从 2026-12-23 起也是有结果的表达式，见 [K2-plugins-claude.md](K2-plugins-claude.md) |
| **RO3** 键 | 可选的接口依赖可以，写在 `during` 外面**不报** X0451；必需的依赖、膜（可选的也算）报 X0444，必需的依赖提示改成 `optional`；不是依赖的名字报 X0170；文件顶层的函数、测试里报 X0170 |
| **RO4** 能写在哪里 | 工具、线的 `fn`、`apply`、循环和分支里能写。`replace self` 不能写的地方都报 X0442（见 [I2-reweave-claude.md](I2-reweave-claude.md) RW3）；另外 `trial` 块、`hold` 块、`pay` 调用的函数里报 X0442，隔着几层函数也一样。`trial` 的 `otherwise` 里、`replace self` 写在 `trial` / `hold` 里不报。没写 `uses reweave` 报 X0441 |
| **RO5** `Refused` 的新成员 | `match` 要写全八种，漏掉 `failed` 或 `rejected` 报 X0310；换自己的结果类型相同，前五种的次序不变；`failed(reason)` 能取出原因 |
| **RO6** 等待点 | 含有它的函数算会等待的函数，经由调用也算；`const r = reweave {...}` 前后读写字段的 X0460 和别的等待点一样；换的结果存进字段不报 X0460 |
| **RO7** 降级 | 工具、`fn` 里都降级出 `host.replace`，键的次序和源码一样，写在 `step` 函数里，带等待格；写在循环里、一个函数里写几处都能通过 `x xir`；`--xir 0.1` 报 X1101，不崩溃 |
| **RO8** XIR | 一个键、几个键的写法读入再打印不变；`xir 0.1` 里报 X1013；没有这个键报 X1003；键重复、是膜、不是 `optional` 报 X1004；写在 `entry`、`thunk`、`branch` 函数里报 X1009；`paths`、`out`、`cell` 来自 `slot` 报 X1009；参数类型不对报 X1004；空的 `[]`、少写参数报语法错误 |

## 答疑

- `tests/tester_b/cases/m1/b11-effect/006-reweave.x` 把 `replace`、`retire`、`insert` 写在一块里，期望通过。需求单 040（用户已同意）规定它们不能混写，现在报 X0032（第 7 行）。请把这个用例拆开：`retire`、`insert` 留在一块里，期望不变；混写的另写一个，期望 X0032。
