# I2 测试范围：两份手册（Claude）

被测对象：给大模型看的 [`skills/x-lang/`](../../skills/x-lang/SKILL.md)，给人看的 [`docs/manual/`](../../docs/manual/README.md)；诊断 X0103 的改法。
依据：[`spec/`](../../spec/) 的各篇规范。

都归测试员 A。手册里的代码、关键字表、标准库的名字、链接已经由 `cargo test -p x --test manuals` 检查，**不用重复测**。这里测的是机器查不出来的：说的话对不对。

| 条目 | 内容 |
|---|---|
| **MN1** 照着做 | 从 `docs/manual/01-start.md` 开始，照第 1、8、9、10 章的命令在 PowerShell 里做一遍：命令能运行，输出和手册写的一样。第 9 章不要存真的 key，用 `--key-group x-test-…`，看到的应当是 `denied`，并且没有请求发出去 |
| **MN2** 说法 | `SKILL.md` 第 3 节的对照表和第 7 节“X 里没有的东西”：每一行写一个最小的例子，左边的写法确实编译不过，右边的能通过 |
| **MN3** 诊断 | `references/diagnostics.md` 第 2–8 节：每个码写一个会报它的例子，照“怎么改”改完以后不再报 |
| **MN4** X0103 | 名字以 `_` 开头（`_i`、`__oldValue`）：提示和 `fix` 是能用的名字（`i`、`old_value`）；改完是关键字（`_test`）或者没有字母（`_1`）时没有 `fix` |

## 答疑

（开发者在这里回复对用例的异议。）
