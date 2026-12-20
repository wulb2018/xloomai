# M5 测试范围：工具说明与参数限制（Claude，语言侧）

被测对象：工具说明的生成（`compiler/lower/src/tools.rs`，命令 `x tools`，以及 `x build` 写出的 `单元名.tools.json`）；工具参数与结果能否编码成 JSON 的检查 X0409（`compiler/sema`）；工具入口在执行工具体之前对参数限制的检查（`compiler/lower/src/strand.rs`）。
依据：[`spec/agent.md`](../../spec/agent.md) v0.2 第 1–3 节；[`spec/types.md`](../../spec/types.md) 1.3（限制的含义、`len` 怎么数）；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0409。
例子：`x tools spec/examples/photo_tools`（agent.md 第 1 节的例子就是它的输出）。

分工：**A1–A4 归测试员 A（Gemini）**，**A5–A7 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/m5/<条目编号>-<主题>/` 下；JSON 的内容用 Rust 测试检查（`x_lower::tools::describe`，或者运行 `x tools` 后解析标准输出）。

要点：

- 宿主那一侧（按 Schema 校验模型给的参数、JSON 与参数记录互转、许可）是 Codex 的 M5 运行时部分，不在这里测。
- 第 4 节（草稿、许可与提交）的流程由宿主实现，这里只测编译器生成的说明里 `preview` 是否正确。

---

| 条目 | 归 | 内容 |
|---|---|---|
| **A1** 说明的结构 | 测试员 A | `x tools` 的标准输出是一个合法的 JSON 对象，只有 `strands` 一个键；诊断只写到标准错误；有检查错误时不输出 JSON、退出码 1；每根线一项，按文件、声明的顺序，没有工具的线 `tools` 为空数组；`strand` 是线的全名（单文件模块名的转写同 xir.md 3.4）、`version` 是主版本；`signature` 与 `x lower` 打印的线头部 `tool` 行一致；`preview` 只在返回 `Preview[T]` 时为 `true`，这时 `output_schema` 是草稿 `T` 的；`effects` 按 `fire`、`pay` 的顺序；没有返回值的工具 `output_schema` 是 `{"type": "null"}` |
| **A2** 文档注释 | 测试员 A | 线和工具的 `description` 来自 `///`：连续几行连起来，两边都是 ASCII 时加一个空格、中文之间不加；空的 `///` 行分段（`\n\n`），连续几个空行只算一次；`参数名: 说明` 的行不进工具的说明，进对应参数的 `description`；`参数名` 不是这个工具的参数时照常留在说明里（`x check` 另报 X0902）；冒号后面是 `//` 的行（例如网址）不算参数说明；没有文档时是空串；记录、字段、选择、分支的文档注释出现在对应的 `description` 里，参数自己的说明优先于类型的说明 |
| **A3** 编码 | 测试员 A | agent.md 第 2 节的表逐行测：每种整数的 `minimum` / `maximum` 是类型的范围（`I64`、`U64` 的界写成精确的整数）；小数、`Char`、`String`、`Bytes`、`Duration`（`pattern`）、`Tokens`、`Unit`；`List`、`Map[String, V]`、键不是 `String` 的 `Map`（`prefixItems` 是键和值的 Schema）；`Option` 的参数、字段不在 `required` 里，Schema 是 `anyOf` 加 `null`；记录（`additionalProperties: false`）、泛型记录（代入后的字段类型）；选择：分支都不带数据也都没有文档时是 `enum`，否则 `anyOf`；区分类型同底层类型；`Result`（`ok` / `err`）、错误的并集（每个成员一项，键是规范类型文本），作参数和作结果一样、`RangeErr`、`OverBudget`；递归的记录用 `$defs` / `$ref`，`$defs` 只在 `input_schema` / `output_schema` 的顶层，输出不会无限展开 |
| **A4** X0409 | 测试员 A | 工具的参数或结果里含有接口、膜、线、函数，或 `Option` 里面是会编码成 `null` 的类型（`Option[Unit]`、`Option[Option[T]]`、`Option[RangeErr]`、底层是 `Unit` 的区分类型）（直接写的，或者藏在记录、选择、列表、`Result`、区分类型里）报 X0409，位置在参数的类型或返回类型上；同样的类型用在 `fn`、`act` 里不报；递归的记录不会让检查卡住 |
| **A5** 限制写进 Schema | 测试员 B | 整数 `in a..=b` → `minimum` / `maximum`；`in a..b` → `maximum` 是 `b - 1`；限制超出类型的范围时取交集；十六进制、二进制、带 `_`、负数的界都换成十进制；小数 `in a..b` → `exclusiveMaximum`；`String len` → `minLength` / `maxLength`；`List len` → `minItems` / `maxItems`；`Bytes len` → `x-minBytes` / `x-maxBytes`（顶层参数另在说明的末尾写字节数）；记录字段、选择分支字段上的限制也写进去 |
| **A6** 入口的检查 | 测试员 B | 用 `x build` 加 `xhost --call`（只支持一个 `I64` 参数）或 Rust 宿主测：参数在范围内时照常执行；超出时调用失败，原因是 agent.md 第 3 节说的文字（写明参数名和范围），工具体没有执行（线的状态不变，可以用另一个工具读出来）；两个端点、不含上限的端点、负数的范围；`String len` 按字符数（中文、emoji 各算一个），`Bytes` 按字节，`List` 按元素个数；草稿工具的 `.draft` 也检查，`.apply` 不再检查；会等待的工具（`step call` 入口）同样检查；没有限制的工具入口里没有多余的检查（用 `x lower` 看） |
| **A7** `x build` 的产物 | 测试员 B | 有工具的线的镜像旁边有 `单元名.tools.json`，内容与 `x tools` 对应那一项相同；没有工具的线、库单元没有；`--xir 0.1` 和 0.2 一样写出 |

## 答疑

（开发者在这里回复对用例的异议。）
