# K2 一种接口，几根线 `many`（语言侧）的测试范围

规范：[types.md](../../spec/types.md) 9.6，[grammar.md](../../spec/grammar.md) 5.3，[xir.md](../../spec/xir.md) 7.9。

都归测试员 A。**只测到 `x lower` 和 `x xir`**：名单、先后、拆出要等循环、断线都归宿主（需求单 093 以后的一张，Codex），做好以前 `x build` 报“未知宿主操作 many”，这是预期的。

示例是 [`spec/examples/formats.x`](../../spec/examples/formats.x) 和 [`spec/xir-examples/many.xir`](../../spec/xir-examples/many.xir)。

| 编号 | 范围和判定 |
|---|---|
| MA1 | 写法：`need x: I@1 many`、`give x: I@1 many`；接口在别的模块、别的包；`many` 是上下文词，仍然能当字段、参数、函数的名字；`x fmt` 后不变 |
| MA2 | 能写的地方：工具、`fn`、`act` 的两边、织入体、`during`、测试以外的任何循环位置；循环里再套循环（同一个依赖也行）、`if`、`match`、`while`、`trial`、`hold`、`together` |
| MA3 | 名字用错：`x.成员()`、插值、赋值、`together for f in x`、`during x` 报 X0455；`replace x with` 报 X0444；循环变量当作值报 X0453，写进插值报 X0322；没有这个成员报 X0330 并提示相近的 |
| MA4 | 循环变量用错：`do f.act成员()` 报 X0455；写在 `undo`、`compensate`、`after quiet` 里报 X0455，整个循环都写在那里面的可以；lambda 里报 X0442 |
| MA5 | 循环里换别的线、装拆插件，直接写、经由函数都报 X0442；换自己（`replace self`）可以；循环以外可以 |
| MA6 | 声明用错：膜、标准库的接口、和 `optional` 一起写（谁在前都一样）报 X0455，每处只报一次 |
| MA7 | 等待点：调用 `f.成员()` 和别的依赖一样算等待，前后读写字段报 X0460 |
| MA8 | 降级：每条离开循环的路（做完、`break`、`return`、`?`、`require` 不成立、`together` 传出错误）都先执行 `host.many_end`，和 `hold` 混着套时从里到外；`continue` 不执行；`--xir 0.1` 报 X1101，不崩溃 |
| MA9 | XIR：读入再打印不变；`xir 0.1` 里报 X1013；和 `optional`、`membrane` 一起写、写在 `during` 的路径里报 X1011；普通的依赖用 `host.many`、`host.many_call`，写了 `many` 的用 `host.call`、`host.act`、`host.replace` 报 X1004；没有这个键报 X1003；`step` 函数里不带等待格报 X1009 |
| MA10 | `x lsp`：循环变量后面的 `.` 列出接口的成员，转到定义、改名照常 |

## 开发者已经跑过的检查

`compiler/sema/src/waits.rs`、`compiler/lower/src/lib.rs`、`compiler/xir/src/lib.rs` 里的单元测试：MA2–MA6、MA8、MA9 的主要情况。

## 答疑

（开发者在这里回复对用例的异议。）
