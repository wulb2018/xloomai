# T3 测试范围：`std.json`（Claude）

被测对象：`std/x/json.x`；约束 `Json` 的检查（`compiler/sema`）；按类型生成的编码、解码（`compiler/lower/src/json.rs`，`rt.xir` 的 `json_str`、`str_join`）；`std.text` 里改写过的 `join`、`repeat`、`slice`、`from_chars`。
依据：[`spec/std.md`](../../spec/std.md) 第 9 节；[`spec/agent.md`](../../spec/agent.md) 第 2、3 节（编码的表和限制）；[`spec/types.md`](../../spec/types.md) 3.1；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0120、X0323、X0360、X0409。

分工：都归测试员 A。只检查的用例放 `tests/tester_a/cases/t3/`，端到端的用 `x test`（`expect` 直接比较结果最方便），放在哪个目录按 [tests/README.md](../README.md)。

`JsonErr` 里 `want`、`got`、`reason` 的文字以后可能改，用例只比较分支、`path`、`line`、`column`。

| 条目 | 内容 |
|---|---|
| **J1** 约束与检查 | `[T: Json]` 能写，自己写的泛型函数可以带着它调用 `json.encode`、`json.decode`；没写约束时调用报 X0360，提示给出写法；`[T: Jason]` 报 X0120。不能编码的类型报 X0360：接口、膜、线、lambda、`Option[Option[I64]]`、`Option[Unit]`、`Option[json.Value]`，以及字段里含有它们的记录、选择、递归类型。`json.decode(s)` 推断不出类型时报 X0323，同一行只报一次；写成 `json.decode[Config](s)`、有类型的 `const`、`return`、`?` 的结果类型里都能推断。工具的参数或结果含 `json.Value`（包括在 `List`、记录里面）报 X0409。`std.json` 不存在的名字报 X0170，私有的（`json.cursor`、`json.raw`）报 X0171 |
| **J2** 编码 | agent.md 第 2 节表里的每一行，和工具结果的写法逐一对照：整数的最小值、最大值（包括 `U64`）；小数（`1.0`、`1e-7`、`-0.0`、NaN、正负无穷，`F32` 的 `0.1`）；`Char`；字符串的转义（引号、反斜杠、`\n`、`\u{1}`、`\u{7f}`、emoji）；`Bytes` 长度除以 3 余 0、1、2；时长（`1500ms`、`2h`、负的、0）；`Tokens`；`Unit`；空的和多项的列表；`Map` 的键是 `String` 时是对象，是 `I64`、`Bool`、选择、区分类型（底层是 `String` 也算）时是 `[键, 值]` 的数组；`Option`；没有字段的记录；带数据和不带数据的分支；`Result`；错误的并集；`RangeErr`。`pretty` 去掉字符串以外的空白后和 `encode` 相同 |
| **J3** 往返 | 每种类型 `decode(encode(x)) == ok(x)`，`decode_strict`、`pretty` 也一样；`from_value(to_value(x)) == ok(x)`；用别的 JSON 实现（例如 Python 的 `json`）生成的随机文本：`parse` 以后再 `encode`，值不变、键的顺序不变 |
| **J4** 不合法的文本 | 改坏的文本，接受与否和别的严格实现相同（区别：重复的键、不成对的 `\uD800` 要拒绝）；报 `syntax`，行、列正确（列按字符数，前面有中文、换行时也对）：空文本、只有空白、末尾多余的内容、多余的逗号、少冒号、少括号、`01`、`+1`、`1.`、`.5`、`1e`、`tru`、`NaN`、注释、单引号、字符串没有结束、字符串里直接换行或制表符、`\x`、`\u12`、单独的 `\uDC00`。128 层的数组可以，129 层报 `syntax` |
| **J5** 类型和范围 | 缺字段 `missing`、重复的键 `duplicate`（记录、`Map`、键值对数组）、类型不对 `wrong_type`、超出范围 `out_of_range`，`path` 都要对：`$`、`$.a`、`$.a[2].b`、`$["a b"]`、`$["a\"b"]`，在分支、`ok` / `err`、键值对里面（`$.m[1][0]`）。整数写成 `3.0`、`1e3`、`"3"` 都是 `wrong_type`；各宽度的边界和刚好超出；`1e400` 解码成 `F64`、`1e39` 解码成 `F32` 是 `out_of_range`。字段上的限制：整数和小数的 `in`（含 `..` 和 `..=`）、`String` / `List` / `Bytes` 的 `len`（字符串按字符数）、`List[String len 1..=4]` 的每一项、`Option`、`Map` 的值、`Result` 里面的、分支字段上的、区分类型底层的。几处都有错时，报从左到右的第一处；`missing` 排在同一个对象里别的错误后面 |
| **J6** 多余的字段 | `decode` 忽略（值是数组、对象时也能正确跳过），`decode_strict` 报 `unknown`，包括里层的记录和分支的字段；被忽略的部分写法不合法时仍报 `syntax` |
| **J7** `Value` 与 `get` | `parse` 的各个分支；`18446744073709551615`、`1e999` 是 `big`，再编码时原样写出；手工构造的 `Value.big("abc")` 编码时断线。`get`：字段、序号、`$["a b"]`、`$`；没有这一项时 `Option` 是 `none`、别的类型是 `missing`；取到了但类型不对时，`path` 从 `$` 写起；写错的路径（空串、`a`、`$a`、`$.`、`$[`、`$[-1]`、`$[01]`、`$.a[0]]`）总是 `syntax`，前面的字段不存在时也一样 |
| **J8** 用在各处 | 泛型函数、方法、工具体、`act` 里；会等待的函数里，`wait` 的前后；解码的结果存进 `keep`、换线以后还在；`xir 0.1` 和 0.2 结果相同；`x lower` 的结果通过 `x xir`；Windows 和 Linux 结果相同 |
| **J9** 大小和速度 | 几 MB 的文本能编码、解码；数据加倍时，时间大约也加倍（以前 `text.repeat`、`slice`、`from_chars` 是平方时间）；类型很大、很多的线能织入（需求单 036） |
| **J10** `std.text` 回归 | T3 的 C4 里 `join`、`repeat`、`slice`、`from_chars` 的各条照旧成立 |
| **J11** 空的包 | 只有 `x.pack`、没有 `.x` 文件的目录：`x check`、`x build`、`x test`、`x tools` 都不崩溃（以前会） |

T3 的 C1 里"`std.fs`、`std.json` 仍不检查名字"现在只剩 `std.fs`。`tests/tester_b/cases/m2/e01-single/007-std-json.x` 写的 `json.parse()` 少一个参数，因为只检查到 `names` 阶段，仍然通过；想改的话写成 `json.parse("{}")`。

## 答疑

（开发者在这里回复对用例的异议。）
