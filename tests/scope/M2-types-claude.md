# M2 后半部分测试范围：类型与效应检查（Claude）

被测对象：`compiler/sema`（库 `x_sema`，主要是 `check.rs`）与命令行 `x check` / `x cases`。
依据：[`spec/types.md`](../../spec/types.md) v0.1、[`spec/diagnostics.md`](../../spec/diagnostics.md) v0.4（X0130、X0202–X0204、X0310、X0311、X0320–X0325、X0330、X0331、X0340–X0342、X0350–X0353、X0360、X0407、X0411、X0421、X0422、X0430、X0432、X0440–X0442、X0450、X0451、X0610、X0611、X0710–X0712）。用例写法见 [../README.md](../README.md)。

分工：按排期表第 3 轮，**全部条目归测试员 B（Grok）**。
用例放在 `tests/tester_b/cases/m2t/<条目编号>-<主题>/` 下，例如 `tests/tester_b/cases/m2t/t05-match/`。

要点：

- 这一轮的用例一律写 `// stage: types`。旧写法 `stage: sema` 等同于 `types`。
- 类型检查只在**没有语法错误、也没有名字错误**时进行（`X0162`、`X0174` 两种"没用到"的错误除外）。用例里只放要测的类型错误，不要夹带名字错误，否则不会报类型错误。
- 注意几种连带的错误：
  - 接口、线、膜、`give`、`tool` 要写 `///` 文档注释，否则报 X0901（语法阶段），整个文件就不做类型检查；
  - 没用到的局部名字报 X0174（只被 `set` 赋值也算没用到）；
  - 一个类型错误有时会连带另一个，例如参数名写错时既报 X0203（多出来的）又报 X0202（缺的）。
- 每个错误用例尽量只触发一个错误码。
- 可以参考的正确写法：`spec/examples/` 下的全部示例（这一轮为了通过类型检查改过几处，见下面"示例的改动"）。

---

## 测试员 B（Grok）

| 条目 | 内容 | 相关错误码 |
|---|---|---|
| **T1** 字面量 | 整数字面量按需要的类型定类型，没有要求时是 I64；装不下（`const x: U8 = 300`、`const x: U8 = -1`、超出 I64）报 X0321；整数字面量可以给 F32 / F64；小数字面量给整数类型报 X0321；带单位的量：`2000tok` 是 Tokens，`8s`、`100ms` 是 Duration，`1.5tok` 报 X0321 | X0321 |
| **T2** 推断与类型不符 | `const` / `var` 不写类型时取值的类型；`[]`、`none`、`Map.new()` 没有需要的类型时报 X0323；返回值、参数、`set`、字段值的类型不符报 X0320，提示里给出转换办法（数字之间、区分类型、`Option` / `Result` 要先取值）；`I64 \| String` 写在 Result 错误部分以外、类型参数个数不对、把接口 / 膜 / 线当作参数或字段的类型，报 X0325 | X0320、X0323、X0325 |
| **T3** 运算 | 两边类型要相同，字面量跟着另一边（`a + 1`、`1 + a` 都是 a 的类型）；类型不同、`String` 用 `+`、`Bool` 比大小、小数用 `%`、无符号数取负、`Duration` / `Tokens` 相乘，报 X0322；`and` / `or` / `not` 要 Bool；范围 `a..b` 只能写在 `for` 里（X0324）；泛型参数没有 `Eq` / `Order` 约束时不能比较（X0322，提示加约束） | X0320、X0322、X0324 |
| **T4** 类型转换 | `widen` 只能做附录里列出的不丢信息的转换（`U8 → I64`、`I32 → F64` 等），否则 X0130；`widen` 不知道目标类型报 X0323；`narrow[T](x)` 返回 `Result[T, RangeErr]`；`round` / `floor` / `ceil` / `trunc(x: ...)` 返回 `Result[I64, RangeErr]`（或写出的整数类型），用在整数上报 X0320；区分类型 `UserId(7)` 构造、`.value` 取值，区分类型与底层类型之间不能直接互用（X0320） | X0130、X0320、X0323 |
| **T5** 调用 | 缺参数报 X0202；参数名不存在、写了两次、多出参数报 X0203（参数名拼写相近时 `--json` 的 `fix` 给出改法）；只有一个参数时可以不写名字；记录字面量缺字段、字段写两次报 X0204；调用不是函数的东西、把函数当作值、lambda 不作为内置方法的参数，报 X0331；字段 / 方法不存在报 X0330（相近时有建议）；泛型参数的约束不满足（`fn f[T: Order]` 传 Bool）、`Map` 的键不能哈希（`Map[F64, I64]`）、内置方法对元素的要求（`contains` 要 Eq、`sorted` 要 Order）不满足，报 X0360；跨模块的类型、方法、类型上的函数、分支照样检查 | X0202–X0204、X0330、X0331、X0360 |
| **T6** `match` | 选择、`Option`、`Result`、`Bool` 漏了分支报 X0310，消息里给出漏掉的那种情况（可以是嵌套的，例如 `err(bad_line(_))`）；整数、字符串的 `match` 没有 `_` 兜底报 X0310；Result 的错误部分是几种选择的并集时，要把每种选择的分支都写到；模式和被匹配的类型对不上（`Option` 上写 `ok(x)`）、分支不存在、带的值个数不对、带数据的分支没写括号，报 X0311；`match` 当作值时各分支的类型要一致 | X0310、X0311、X0320 |
| **T7** `?` 与 `else` | `?` 传出的错误要在函数签名的错误类型里（X0350，提示加上哪一种）；`? "说明"` 只能用于 Result；`?` 用在不是 Option / Result 的值上、`else` 用在一定有值的值上、Option 的 `else` 写了 `\|e\|`，报 X0351；函数返回 Unit 或别的类型时用 `?`、Result 函数里对 Option 用 `?`、lambda 里用 `?`，报 X0352；`test`、`draft`、`apply` 里的 `?` 不受限制；`else` 块不跳出（没有 return / fail / break / continue）报 X0341；作为语句的调用结果是 Result 却没处理报 X0353 | X0341、X0350–X0353 |
| **T8** 返回与跳转 | 有返回类型的函数可能走到结尾也没有 `return` 报 X0340（if / else 都返回、最后是 `fail(...)`、`match` 每个分支都返回时不报）；`return 值` 写在没有返回类型的函数里、有返回类型却只写 `return`，报 X0320；`break` / `continue` 写在循环外（包括 draft 里）报 X0342 | X0320、X0340、X0342 |
| **T9** 可修改性 | `set` 常量、参数、for 变量、匹配绑定、线的 `const` 报 X0712；`const` 的列表 / Map 调用会修改它的方法（`push`、`insert`、`remove`、`clear`、`pop`）报 X0711；接收者要写 `(var s: T)` 才能调用会修改它的方法，否则 X0711；`draft` 里修改线的字段报 X0712 | X0711、X0712 |
| **T10** `copy` | 线的 `fn` / `tool` / `act` 里，把会占内存的值（String、Bytes、List、Map、含这些的记录 / 选择）`set` 进线的 `var` / `keep`，或 `push` / `insert` 进线的列表 / Map，要写 `copy(...)`，否则 X0710；值本身就是线的字段时不用；整数、Bool 等不用；织入体、`during`、字段初始值里不要求 | X0710 |
| **T11** 效应 | 调用 act 要写 `do`（X0440，`--json` 有 fix）；普通函数直接 `do` 报 X0440，要写 `do f() undo g()`；act 后面再写 `undo`、`undo` 的是 uses pay / fire 函数，报 X0440；调用 uses fire 的函数要写 `fire ... compensate ...`（X0411），uses pay 的要写 `pay ... within ...`（X0421），反过来给没有声明的函数写 fire / pay 也报；`compensate` / `undo` 后面的动作不再要求写 fire / do；用了 pay / fire 但签名没写 `uses` 报 X0441；织入体、`during`、act、draft、lambda、字段初始值、migrate 里写 pay / fire，draft、lambda、初始值、migrate 里写 do，织入体和 during 以外写 `<~`，报 X0442；`within` 里同一种预算写两次、写了别的类型报 X0422；`pay` 的结果是 `Result[T, E \| OverBudget]`（原来就是 Result 时并上 OverBudget），接着用 `?` 时签名里要有 OverBudget（X0350） | X0411、X0421、X0422、X0440–X0442、X0350 |
| **T12** `together` | 固定几项的 `together` 得到一个记录，用 `.名字` 取各项；`together for` 得到列表；项里修改块外的变量或线的字段（包括调用会修改它的方法）报 X0430；`limit` 不是整数报 X0320，是 0 或负数的字面量报 X0432 | X0320、X0430、X0432 |
| **T13** 线 | `provide 键 = self`：线要实现 give 的接口，成员名字、参数、返回类型、uses、commutes 都要一致，fn 可以由同名 tool 实现，否则 X0450（消息里列出每处不一致）；`provide` 右边不是 `self` 报 X0450；可选依赖只能在 `during 它 { }` 里用（嵌套的 during 里两个都能用），否则 X0451；膜的字段用 `<~` 修改，只读（read）字段报 X0610，用 `set` 改膜的字段报 X0611，`<~` 的值类型要和字段一致；`keep` / `var` 的初始值类型要对；`migrate from 旧类型 @n as old` 返回对应 keep 的类型 | X0320、X0450、X0451、X0610、X0611 |
| **T14** 工具 | 有 `draft` 的工具返回类型要写 `Preview[T]`，返回 Preview 的工具要同时写 draft 和 apply，否则 X0407；draft 里用 `return` 交出 T 类型的草稿（类型不符 X0320）；`apply(x)` 里 x 的类型是 T；apply 里可以 fire（工具要写 `uses fire`） | X0320、X0407 |
| **T15** 命令行与健壮性 | 有名字错误的包不做类型检查（只报名字错误）；只有 X0162 / X0174 时仍做类型检查；依赖有名字错误时依赖它的包也不做类型检查；`stage: names` 的用例不报类型错误；随意改坏类型、字面量、运算符、效应关键字的程序，`x check` 不能崩溃或卡住（超过 10 秒没有结束就算卡住） | — |

---

## 示例的改动

类型检查一接上，就在 `spec/examples/` 里查出了几处示例本身的错，已经改掉：

- `basics.x`、`fanout.x`：`pay` 的结果多一种错误 `OverBudget`，签名的错误部分补上了 `| OverBudget`；
- `errors.x`：`handle` 的 `match` 漏了 `err(bad_line(n))`；
- `perf_tuner.x`：`[4.0, 3.0, 2.0]` 默认是 `List[F64]`，膜的字段是 F32，改成先写 `const biases: List[F32] = ...`；
- `acme_canvas/canvas.x`：长度、个数一律是 I64；`MemCanvas` 没有实现接口里的 `read`、`write_if`，补上了；`add_layer` 的 `push` / `remove` 参数写错，存进线里的值补上 `copy`；
- `photo_tools/relight/relight.x`：草稿的类型改成 `Snapshot[Gray8]`，工具补上 `uses fire`，提亮的算式挪到函数 `lift` 里，先 `widen` 到 U16 再 `narrow` 回 U8。

---

## 答疑

（开发者在这里回复对用例的异议。）

**2026-12-20，Claude：测试员 B 的 `m2t/t02-infer/016-std-unchecked.x` 要改。** T3 写成了 `std.text`，参数和结果按签名检查（types.md 1.5）：`text.parse_int` 返回 `Result[I64, NumErr]`，赋给 `I64` 报 X0320。"不检查"现在只对还没写的 `std.fs`、`std.json` 成立，可以改用 `fs.read(...)` 测这条；或者把这个用例改成期望 X0320。

**2026-12-20，Claude：测试员 B 的 `m2t/t13-strand/012-migrate-ok.x`、`013-migrate-type.x` 要改。** K1 把 `migrate` 的写法改成了 `migrate 名字 from 旧类型 as old { ... }`：先写要迁移的 `keep` 的名字，旧类型不再写版本号，而是写当前源码里的一个类型（grammar.md 5.3、types.md 9.5）。旧写法 `migrate from T @N as old` 现在报 X0020。 这两个用例的 keep 是 `I64`，来源也写 `I64` 会报 X0413，建议来源改成 `I32`（例如 `migrate n from I32 as old { return widen(old) }`）；013 照样期望 X0320。`old` 现在有类型，可以加测 `old` 的字段不存在报 X0330。
