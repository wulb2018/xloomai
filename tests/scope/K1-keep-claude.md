# K1 测试范围：`keep` 的交接与 `migrate`（Claude，语言侧）

被测对象：`migrate` 的语法（`compiler/syntax`）；`migrate` 的检查（`compiler/sema` 的 `check.rs`、`waits.rs`）；keep 表、结构文本、交接函数和织入时的标志（`compiler/lower` 的 `strand.rs`、`layout.rs`）；XIR 的 keep 行和 migrate 行（`compiler/xir`）。
依据：[`spec/types.md`](../../spec/types.md) 9.5；[`spec/xir.md`](../../spec/xir.md) 6.3、12.5；[`spec/grammar.md`](../../spec/grammar.md) 5.3；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0412–X0414、X0442、X1103。

分工：**C2 归测试员 A（Gemini）**，**C1、C3 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/k1/<条目编号>-<主题>/` 下。

要点：

- 运行时的交接由 Codex 实现（需求单 020 的回单 [020-codex-to-claude-k1-handoff.reply.md](../../../coord/020-codex-to-claude-k1-handoff.reply.md)）。实现之前，换线后 `keep` 仍从初始值开始，这是预期的；C3 等 Codex 的回单再测。
- 库函数 `x_lower::lower` 产出 `xir 0.1`，没有 keep 表；`x lower` / `x build` 默认是 0.2。

---

| 条目 | 归 | 内容 |
|---|---|---|
| **C1** 写法与检查 | 测试员 B | `migrate 名字 from 类型 as old { ... }` 通过；旧写法 `migrate from T @N as old` 报 X0020；名字不存在、名字是 `var` 报 X0412；来源类型和 keep 现在的类型相同、同一个 keep 有两个来源类型相同的 `migrate` 报 X0413（来源类型不同的几个 `migrate` 可以并存）；`migrate` 里用线的 `var`、`keep`、`fn`、`act`、`tool`、依赖、`self` 报 X0414（写在 `migrate` 里的 lambda 里也算），线的常量、模块里的函数、泛型函数可以用；`migrate` 里 `wait`、`together`、调用会等待的模块函数报 X0442；`do`、`pay`、`fire`、`<~` 照常报 X0442；`old` 的类型就是来源类型：字段不存在报 X0330、类型不符照常报；返回类型不是 keep 的类型报 X0320；有路径没有 `return` 报 X0340；`fail` 可以；`old` 没用到不报错；来源可以是泛型记录的实例、选择、内置类型（`I32` → `I64` 用 `widen`） |
| **C2** 降级与 XIR | 测试员 A | `x lower`（0.2）的线头部：每个 keep 一行（名字、规范类型、`at`、`flag`、`shape`、`out`、`in`），每个 `migrate` 一行；`var` 没有行；`--xir 0.1` 没有这些行，`keep` 照常每次初始化；keep 的类型和来源类型写进类型表；`out`、`in`、`migrate` 的函数都是 `entry`，`x xir` 校验通过；结构文本（xir.md 6.3）：记录、泛型记录的实例、选择（有数据、无数据的分支）、`Option`、`Result`、错误并集（按成员规范文本排序）、区分类型写底层类型、递归类型写 `^n`、记录改名后结构文本不变；来源和 keep 结构相同（名字不同）、两个 `migrate` 来源结构相同报 X1103；keep 写了限制时 `in` 和 `migrate` 的函数检查限制（不满足时 `host.report` 后 `cancel`）；织入体里 keep 的初始值只在标志为 0 时求，求完设标志；手写的 XIR：0.1 单元里写 keep 报 X1013、keep 名字重复报 X1011、值越出状态区或没对齐、标志和值或别的标志重叠报 X1010、`out` / `in` / migrate 的函数不是 `entry` 报 X1008、`migrate` 没有对应的 keep、结构和 keep 相同、同一个 keep 的 migrate 结构重复报 X1011；打印后再读入不变 |
| **C3** 端到端（等 Codex） | 测试员 B | 用 `xhost --replace` 或 Rust 宿主：结构相同的 keep 原样交接（包括 `String`、`List`，旧镜像解除映射后值仍完好）；记录改名、换模块后仍交接；结构不同、有 `migrate` 时按它换算；有几个 `migrate` 时选来源结构对的那个；结构不同又没有 `migrate` 时换线被拒绝、旧版本照常运行；交接来的值不满足新的限制、`migrate` 里 `fail` 时换线失败、退回旧版本且旧状态完好；旧版本有、新版本没有的 keep 丢弃，新版本新增的 keep 照常初始化；`var` 换线后重新初始化；工具里直接 `set` 的 keep 保留，织入体里用 `act` 改的 keep 随撤销退回；依赖离开再回来时 keep 保留、`var` 重新初始化；旧版本从没激活过时新版本照常初始化；`--xir 0.1` 的镜像不交接 |

## 答疑

（开发者在这里回复对用例的异议。）
