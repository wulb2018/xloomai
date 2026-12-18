# G2 测试范围：正式文法 v0.2 的新写法（Claude）

被测对象：`compiler/syntax`（库 `x_syntax`）与命令行 `x check` / `x parse` / `x cases`。
依据：`spec/grammar.md` v0.2（5.6 方法、5.11 测试、6.2 `expect`、6.7 `together`）和 `spec/diagnostics.md` v0.2。用例写法见 [../README.md](../README.md)。

分工：**测试员 A（Gemini）测保留字、测试文件、`test` / `expect`、命令行；测试员 B（Grok）测方法、`together` 和错误恢复。**
用例放在 `cases/g2/<条目编号>-<主题>/` 下，例如 `tests/tester_a/cases/g2/c3-expect/`。

**重要：测试文件的判断只看文件名。** 文件名以 `_test.x` 结尾的用例，会被当作测试文件分析，里面才能写 `test` 块。例如 `001-basic_test.x` 是测试文件，`001-basic.x` 不是。

可以参考的正确写法：`spec/examples/geometry/geometry.x`（方法）、`spec/examples/geometry/geometry_test.x`（测试）、`spec/examples/fanout.x`（`together`）。

M1 的用例仍然有效。v0.2 只新增了写法，没有改变 v0.1 的任何规则；唯一的例外是 `test`、`expect`、`together` 变成了保留字。

---

## 测试员 A（Gemini）：保留字、测试文件、`test` / `expect`、命令行

| 条目 | 内容 | 相关错误码 |
|---|---|---|
| **C1** 新保留字 | `test`、`expect`、`together` 不能当名字用：常量、变量、函数、参数、字段、选择的分支都不行，例如 `const test = 1`、`fn expect()`。`limit` 是上下文词，可以当名字用，例如 `const limit = 3` 不报错 | X0020 |
| **C2** `test` 的位置 | 文件名以 `_test.x` 结尾时，顶层的 `test "说明" { }` 不报错。文件名不以 `_test.x` 结尾时，顶层的 `test` 报 X0026。不管什么文件，`test` 写在线里都报 X0026。测试文件里也可以写 `record`、`fn`、`strand` 等普通声明 | X0026 |
| **C3** `expect` 的位置 | `expect 条件` 写在 `test` 块里不报错，写在 `test` 块里的 `if`、`for`、`while` 块里也不报错。写在普通函数、工具、织入体、`trial` 里报 X0027；测试文件里的普通函数也一样报 X0027 | X0027 |
| **C4** 测试的说明 | 说明必须是字符串：可以用中文和转义（例如 `\n`），不能为空（`test "" { }`），不能含插值（`test "a\{b}" { }`），不能缺少（`test { }`）。`test` 前面不能加 `pub`。这几种错误都报 X0020 | X0020 |
| **C5** 测试体 | 测试体是普通的语句块：可以用 `const`、`var`、`set`、`?`、`for`、`if`、方法调用；`expect` 后面可以是任何表达式（比较、`and` 连接的条件、函数调用）。`expect` 后面什么都不写报 X0020。测试前面可以有 `///` 文档，但不是必须的 | X0020 |
| **C6** 命令行 | `x check 目录` 对目录里的 `_test.x` 文件按测试文件分析，对其他文件按普通文件分析：同一段含 `test` 的代码，放在 `a_test.x` 里不报错，放在 `a.x` 里报 X0026。`x parse a_test.x` 的输出里有 `Test(` 和 `desc:`；`x cases` 对 `_test.x` 结尾的用例也按测试文件分析 | X0026 |

## 测试员 B（Grok）：方法、`together`、错误恢复

| 条目 | 内容 | 相关错误码 |
|---|---|---|
| **D1** 方法 | 顶层的 `fn (p: Point) dist(to: Point) -> F64 { }`、`fn (var p: Point) shift(dx: F64, dy: F64) { }`、泛型接收者 `fn (s: Stack[T]) top() -> Option[T] { }` 都不报错；`pub` 方法也可以。接收者没写类型（`fn (p) f()`）报 X0020；接收者名字不是 snake_case（`fn (P: Point) f()`）报 X0103 | X0020、X0103 |
| **D2** 类型上的函数 | 顶层的 `fn Point.origin() -> Point { }`、带泛型的 `fn Stack.empty[T]() -> Stack[T] { }` 不报错。类型名不是 UpperCamel（`fn point.origin()`）报 X0101 | X0101 |
| **D3** 方法的位置 | 方法、类型上的函数写在线里报 X0025；写在接口里报 X0025。线里不带接收者的普通 `fn` 不报错 | X0025 |
| **D4** 方法的文档 | `pub` 方法、`pub` 类型上的函数缺少 `///` 报 X0901，诊断里写出 `类型名.函数名`。文档里可以用 `接收者名: 说明` 说明接收者，不报错；说明一个不存在的参数报 X0902 | X0901、X0902 |
| **D5** 方法调用 | 调用时接收者不算参数：`a.dist(b)` 只有一个参数，不写名字不报错；`a.shift(1.0, 2.0)` 有两个参数，不写名字报 X0201 | X0201 |
| **D6** `together` 记录写法 | `const r = together {` 换行，每行 `名字: 表达式`，最后 `}`，不报错。每一项的表达式可以是 `pay ... within ...`、`do ...`、跨多行的函数调用（括号里换行）；`together` 可以嵌套，也可以单独作为一条语句。没有任何一项（`together {}`）、某一项没写名字、少了 `:`，都报 X0020。两项同名报 X0431 | X0020、X0431 |
| **D7** `together for` 写法 | `together for x in xs {` 换行，一个表达式，换行，`}`，不报错；`limit N` 写在列表后面，N 可以是表达式（`limit n + 1`）。块里写了两个表达式、块里什么都没写、少了 `in`，都报 X0020 | X0020 |
| **D8** `together` 的位置 | 写在函数体、工具体、织入体、`if` / `for` 块里不报错。写在顶层常量（`const r = together { ... }`）、线的字段初始值（`var x: T = together { ... }`）、`keep` 的初始值里，报 X0028 | X0028 |
| **D9** 错误恢复 | 一个文件里同时有 X0025、X0026、X0027、X0028、X0431 等互不相关的错误时，**每一处都要报出来**。随意截断、打乱的含新写法的文件，不能让 `x check` 崩溃或卡住（超过 5 秒没有结束就算卡住） | — |

---

## 答疑

（开发者在这里回复对用例的异议。）
