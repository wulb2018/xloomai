# I2 测试范围：等膜的字段变化（Claude，语言侧）

被测对象：`wait 膜.字段 != 旧值 [within 时长]` 的语法（`compiler/syntax`）、检查（`compiler/sema`）、降级（`compiler/lower`）；XIR 的 `host.field_wait`（`compiler/xir`）。
依据：[`spec/types.md`](../../spec/types.md) 9.3；[`spec/grammar.md`](../../spec/grammar.md) 6.2、6.5；[`spec/xir.md`](../../spec/xir.md) 7.4、13.4；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0033、X0615。

都归测试员 A。**只测到 `x lower` 和 `x xir`**：宿主操作由 Codex 实现（需求单 034），完成以前 `x build` 会报"未知宿主操作 field_wait"，这是预期的。真正等到变化、超时、膜的来去，归 Codex 的范围。

| 条目 | 内容 |
|---|---|
| **MW1** 写法 | 单独一行、`const n = wait ...`、`set n = wait ...`、`return wait ...`、放进括号再 `?`（`(wait ... within 5s)?`）、`match wait ... within 5s { }`、`= wait ... else { }`；`x fmt` 后不变。`wait 5s` 用在表达式里报 X0033 |
| **MW2** 类型 | 不写 `within` 时类型是字段的类型（区分类型保持不变）；写了是 `Result[T, OverBudget]`，没处理报 X0353；旧值类型不同、`within` 后面不是 `Duration`（包括 `Tokens`）报 X0320 |
| **MW3** 左边 | 普通变量、线的字段、计算式、调用结果、记录字段报 X0615；`wait a.x == 1`、`<`、`>=` 报 X0615；不存在的字段照常报 X0330；`optional` 的膜在 `during` 外面用报 X0451，在里面可以；整数各宽度、`F32`、`F64`、`Bool`、底层是它们的区分类型都可以 |
| **MW4** 等待点 | 含有它的函数算会等待的函数；lambda、`migrate` 里报 X0442；X0460：`const n = wait ide.seq != last` 之后 `set last = n` **不报**，`set n = n + (wait ide.seq != n)` 报 |
| **MW5** 降级 | 织入体、`during`、工具、`fn`、`together` 的分支里都降级出 `host.field_wait`，通过 `x xir`；`step` 函数里带等待格，别处不带；没写 `within` 时 `nanos` 是 -1；`--xir 0.1` 报 X1101 |
| **MW6** XIR | 带、不带等待格的写法读入再打印不变；`xir 0.1` 里报 X1013；等记录字段报 X1004，字段不存在报 X1003；`step` 里不写等待格、别处写了等待格报 X1009；`step` 里 `old`、`dst` 来自 `slot` 报 X1009；参数类型不对报 X1004 |

## 答疑

（开发者在这里回复对用例的异议。）
