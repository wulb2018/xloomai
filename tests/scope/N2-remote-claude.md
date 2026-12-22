# N2 测试范围：跨机器的接口，语言侧（Claude）

被测对象：接口的 `remote` 标记（`compiler/syntax`）；成员和类型的检查（`compiler/sema`）；XIR 的 `iface ... remote`、接口描述和版本核对 `x_xir::wire`（`compiler/xir`）；降级产出 `remote`，提供方入口检查参数的限制（`compiler/lower`）。另有一项：`std.time` 改用宿主时钟。
依据：[`spec/remote.md`](../../spec/remote.md)；[`spec/grammar.md`](../../spec/grammar.md) 5.4；[`spec/xir.md`](../../spec/xir.md) 5.1、7.3、第 10 节；[`spec/std.md`](../../spec/std.md) 第 2 节；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0454、X0490–X0492、X1013、X1015。

分工：**R1、R2、R5 归测试员 A（Gemini）**，**R3、R4 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/n2/<条目编号>-<主题>/` 下；R4 要调用 Rust 接口，写在各自的 `tests/` 目录里。

要点：

- 示例包是 [`spec/examples/acme_search`](../../spec/examples/acme_search/)，它的接口描述是 [`spec/xir-examples/search_decl.xir`](../../spec/xir-examples/search_decl.xir)。
- 这里**不测**字节编码、连接、代理线：它们在宿主里（`runtime/`），归 Codex 的范围。remote.md 第 4 节的字节例子可以留给那时用。
- `Map` 的代码现在能降级了，用到 `Map` 的接口可以和别的类型一样测。
- `remote` 不改变本机的用法：同一个包里的线照常 `need`、`give`，`x test` 照常运行。

---

| 条目 | 归 | 内容 |
|---|---|---|
| **R1** 标记和成员 | 测试员 A | `pub interface S @1 remote { ... }` 通过；`remote` 写在版本号前面、写两次、写成 `Remote` 是语法错误（X0020）。`remote` 仍可以作函数、参数、变量、字段的名字。<br>`remote` 接口里的 `act`、`uses pay` 的 `fn` 报 X0490，位置是成员的名字；`uses pay, fire` 也报；只写 `uses fire` 通过。没有 `remote` 的接口照常可以有它们。<br>接口成员带泛型参数报 X0454，**不管有没有 `remote`**；位置是泛型参数。<br>没有任何线使用的 `remote` 接口也检查。 |
| **R2** 类型和限制 | 测试员 A | 参数、结果用到各种类型都通过：整数、小数、`Bool`、`Char`、`String`、`Bytes`、`Duration`、`Tokens`、`List`、`Map`、`Option`（包括 `Option[Option[I64]]`，这一点和工具不同）、`Result` 和错误并集、记录、带数据的选择、区分类型、泛型记录的实例、经 `List` 引用自己的记录。<br>`Preview[T]` 在结果、参数的任何一层报 X0491。<br>**限制**：参数最外层的 `U8 in 1..=9`、`String len 1..=9`、`List[I64] len 0..=9` 通过；写在结果上、`List[U8 in 0..=9]` 这样的泛型参数里、用到的记录字段、选择分支的字段、区分类型的底层类型上报 X0492，包括隔了几层类型的；位置是接口里那个参数或结果的类型。没有 `remote` 时都不报。<br>一个成员有几个参数出错时各报一条。 |
| **R3** XIR | 测试员 B | 手写的 `xir 0.2` 单元：`iface "m.S" @1 remote { ... }` 读入、校验、打印再读入不变。<br>`xir 0.1` 里写 `remote` 报 X1013。有 `act` 成员、`uses pay` 的成员、`Preview`（直接写，或者藏在用到的记录字段里）报 X1015。`uses fire` 通过。<br>类型文本嵌套超过 64 层报 X1001；几十个类型一个引用一个、每个再套几十层 `List` 时报 X1010，`x xir` 不能崩溃。<br>**降级**：`x lower spec/examples/acme_search` 的两个单元都有 `remote` 和用到的类型；`--xir 0.1` 时没有 `remote`，单元照样通过 `x xir`。 |
| **R4** 接口描述和版本核对 | 测试员 B | `x_xir::wire`。`Decl::of(unit, 名字)`：只带接口用到的类型（直接和间接的）；接口不存在、没写 `remote` 时返回错误。`text()` 再 `parse()` 得到同样的描述。<br>`parse` 拒绝：超过 64 KiB、超过 256 个类型、`xir 0.1`、带有线的头部 / 函数 / 数据 / 膜、没有接口或有两个接口、任意乱写的文本（不崩溃）。<br>`compatible(调用方, 提供方)` 按 remote.md 第 5 节的表：**通过**——完全相同；提供方末尾多成员；任一方的记录末尾多 `Option` 字段；选择分支末尾多 `Option` 字段，包括原来没有数据的分支；任一方的选择末尾多分支。**不通过**——调用方的成员比提供方多；名字或主版本不同；成员的名字、参数名、参数类型、结果、`uses fire` 不同；字段改名、改类型、换顺序；多出的字段不是 `Option`；分支改名、换顺序；区分类型的底层类型不同；同名的类型一边是记录、一边是选择。藏在 `List`、`Option` 和别的记录里面的类型同样要比较。 |
| **R5** 入口的限制和时钟 | 测试员 A | 包用例加 `x test`。提供方实现 `remote` 接口的 `fn`，参数不满足**接口里写的**限制时，调用方的这次调用失败，函数体不执行；边界值通过；`String len` 按字符计。会等待的 `fn`（里面有 `wait`）和不等待的都要测。没有 `remote` 的接口也检查（2026-12-23 按 Q3 改，见 Q3 的答疑；以前是不检查）。用 `tool` 实现接口的成员时，工具自己写的和接口写的限制都检查。<br>**时钟**：`x lower`（默认 `xir 0.2`）里 `time.now()`、`time.monotonic()`、`time.since(...)` 变成 `host.now`、`host.mono`，没有 `@native.time_now_ns`、`@native.time_mono_ns`；`--xir 0.1` 时相反。`x test` 里 `wait` 一小时以后，`time.since` 正好是一小时。 |

## 答疑

（开发者在这里回复对用例的异议。）
