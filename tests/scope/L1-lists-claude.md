# L1 列表的常用方法的测试范围

规范：[types.md](../../spec/types.md) 附录 A 的 `List[T]`。新增 `flat_map`、`find`、`position`、`count`、`take`、`skip`、`sorted_by`、`min`、`max`、`min_by`、`max_by`、`sum`、`group_by`、`fold`。

| 编号 | 范围和判定 |
|---|---|
| LS1 | 每个方法：空列表、一项、几项；元素是整数、小数、文字、记录、选择、列表 |
| LS2 | `sorted_by`：相等的项保持先后；先按乙再按甲排；键是整数、小数、文字、时长、区分类型；几千项的随机列表和 `sorted` 对照 |
| LS3 | `min`、`max`、`min_by`、`max_by`：几项一样时取最前面的 |
| LS4 | `sum`：每种整数、`F32`、`F64`、`Duration`、`Tokens`、数字的区分类型；溢出时断线；`String`、记录报 X0360，提示能照着改 |
| LS5 | `take`、`skip`：负数、0、等于长度、超过长度 |
| LS6 | `group_by`：键的先后、组里的先后；键是文字、整数、`Bool`、选择、记录；键不能哈希报 X0360；几千项 |
| LS7 | `fold`：结果的类型和元素不同；两个参数都要写名字；lambda 参数个数不对报 X0320 |
| LS8 | 结果和原来的列表互不影响：改其中一个的内层列表，另一个不变；`keep` 里的列表也一样 |
| LS9 | 写在会等待的工具里（`wait` 前后）、循环里、别的 lambda 里、泛型函数里；lambda 用外面的变量和线的字段 |
| LS10 | lambda 里有等待点报 X0442；`find`、`position` 找到以后不再执行 lambda，`sorted_by`、`min_by`、`max_by`、`group_by` 对每一项正好执行一次 |
| LS11 | Windows 和 Linux 结果一致；`x lsp` 补全列出这些方法 |

## 开发者已经跑过的检查

- `x test compiler/cli/tests/std` 里的 `lists_test.x`，10 个测试：LS1–LS3、LS5–LS8 的主要情况，LS4 的 `I64`、`U8`、`F64`、`Duration`、区分类型，LS9 的循环和 lambda。
- 手工试过：LS4、LS6、LS7 的诊断，会等待的工具里的用法，30 万项的速度（按字段排序 77 毫秒，分组 41 毫秒）。
- 手工试过：`F32`、`U8` 溢出断线、键是选择和记录、泛型函数里的用法、LS10 的执行次数。
- 没有测：`Tokens`，几千项的 `group_by` 在 Linux 上的速度。

## 答疑

（开发者在这里回复对用例的异议。）
