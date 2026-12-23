# X 语言规范 · 类型与效应检查

版本：v0.1（2026-12-18；2026-12-19 补充 3.2 插值的写法；同日按 W1 补充 8.4、8.5，见 [concurrency.md](concurrency.md)；2026-12-20 按 K1 重写 9.5；2026-12-22 按 I2 增加 8.6、8.7，9.3 增加等字段变化和膜的来去，补上 `Unit` 的值 `()`；同日 `Map` 可以写进插值，附录 A 写明顺序和代价；2026-12-23 按 I2 在 9.5 写明关掉宿主以后的 `keep`）

本文规定 `x check` 在名字解析（[modules.md](modules.md)）之后做的检查：类型、调用、`match`、`Result` 与 `?`、效应标记、可修改性、线的接口。文法见 [grammar.md](grammar.md)，诊断码见 [diagnostics.md](diagnostics.md)。

**什么时候做类型检查：** 一个包（连同它的依赖）没有语法错误、包清单错误和名字错误时才做。`X0162`（`use` 没用到）和 `X0174`（局部名字没用到）不影响含义，有它们也照样做类型检查。

---

## 1　类型一览

| 类别 | 类型 | 说明 |
|---|---|---|
| 布尔 | `Bool` | `true`、`false` |
| 整数 | `I8` `I16` `I32` `I64` `U8` `U16` `U32` `U64` | 溢出时断线（`fail`） |
| 小数 | `F32` `F64` | |
| 字符 | `Char`、`String`、`Bytes` | `String` 是 UTF-8，不可变 |
| 空 | `Unit` | 没写 `->` 的函数返回 `Unit`；值写成 `()`，例如 `ok(())` |
| 量 | `Duration`、`Tokens` | 见 1.1 |
| 组合 | `List[T]`、`Map[K, V]`、`Option[T]`、`Result[T, E]` | `E` 可以写成几个错误类型并列：`Result[Config, ReadErr \| ParseErr]` |
| 工具 | `Preview[T]` | 草稿，见 9.4 |
| 预置的错误 | `RangeErr`、`OverBudget` | 见第 4 节、8.3 |
| 自己定义的 | `record`、`choice`、`distinct` | 可以带泛型参数 |
| 依赖 | 接口、膜 | 只能出现在 `need` / `give` 后面，见第 9 节 |

类型写错了报 `X0325`：类型参数的个数不对（`List[I64, I64]`、只写 `Option`），`|` 写在 `Result` 的错误部分以外，或者把接口、膜、线当作普通类型（`fn f(c: Canvas)`）。

记录、选择、区分类型的值直接放在使用它的地方，所以一个类型的值里面不能再直接放着它自己（`record Node { next: Option[Node] }`，或者两个记录互相包含）：这样的值没有尽头，报 `X0326`。`List` 和 `Map` 的内容放在别处，可以这样写：`record Node { next: List[Node] }`。

### 1.1　量

| 写法 | 类型 |
|---|---|
| `5ns` `5us` `5ms` `5s` `5min` `5h`，以及 `1.5s` 这样的小数 | `Duration` |
| `2000tok` | `Tokens`，只能是整数 |

- 同一种量可以相加、相减、比较大小。量不能和普通数字混用：`wait 100` 报 `X0320`，要写 `wait 100ms`。
- 两种量之间、量与数字之间都不能乘除。

### 1.2　区分类型 `distinct`

```x
pub distinct UserId = U64

const id = UserId(7)          // 用类型名包一层
const n: U64 = id.value       // .value 取出里面的值
```

- `UserId` 和 `U64` 不能混用，`const id: UserId = 7` 报 `X0320`。
- 底层是数字的区分类型，同一种之间可以做 `+ - * / %` 和比较，结果还是这个区分类型。
- 区分类型的名字后面直接跟 `(值)`，就是包一层，这是唯一的写法。

### 1.3　范围和长度限制

`U8 in 1..=128`、`String len 1..=200` 在类型检查时就是 `U8`、`String`。限制在运行时检查。`len` 的长度：`String` 按字符（Unicode 标量值）计，`Bytes` 按字节，`List` 按元素个数。小数的 `NaN` 不在任何范围里。

**在哪里检查、不满足时怎样：**

| 写在哪里 | 什么时候检查 | 不满足时 |
|---|---|---|
| 工具的参数 | 执行工具体之前 | 这次调用被拒绝（[agent.md](agent.md) 第 3 节） |
| 别的线调用的 `fn`、`act` 的参数（接口里写的和提供方自己写的都算） | 提供方的入口，执行函数体之前 | 这次调用被取消，提供方不受影响（`remote` 接口见 [remote.md](remote.md) 第 3 节）。临时：不带 `remote` 的接口的 `fn` 还没有查，等旧用例改好（[Q3 范围](../tests/scope/Q3-limits-claude.md)的答疑） |
| 自己的 `fn`、`act` 的参数，返回类型 | 进入函数体时；`return` 时 | 断线 |
| 记录的字段、选择分支的字段、区分类型的底层类型 | 做这个值的时候 | 断线。`json.decode` 报 `out_of_range`，不断线（[std.md](std.md)） |
| `const`、`var`、`keep` 写的类型 | 初始值，以及每次 `set` | 断线 |

- `set` 按被改的那个位置声明时写的类型检查：名字、线的字段、记录的字段、列表的一项（`set all[0].count = n`）。
- 对写了限制的列表、映射调用 `push`、`insert`，先检查放进去的那一项（键、值），改完再检查长度。`remove`、`pop` 改完也检查长度。
- 里面各层的泛型参数上的限制一起检查：`List[U8 in 0..=9]` 的每一项，`Map` 的键和值，`Option`、`Result`、`Preview` 里面的值。这样的检查要走一遍所有的项，只在写了限制的地方付这个代价。
- **限制属于写它的地方，不属于值。** 把写了限制的名字传给没写限制的函数，那个函数里不再检查。
- 编译时不判断字面量是否满足限制（第 12 节）。

### 1.4　`view`

`view T` 目前和 `T` 相同。M6 的膜没有用到它：膜的字段每次读取都复制一份（9.3），不需要只读视图。`view` 留给以后（例如不复制地读一大块共享内存）。

### 1.5　标准库模块

标准库见 [std.md](std.md)。它的函数、类型和别的模块的一样检查。

---

## 2　字面量与类型推断

**期望的类型决定字面量的类型。** 写了类型的 `const` / `var`、函数参数、返回值、记录字段、比较或运算的另一边，都会给出期望的类型。

| 字面量 | 有期望的类型时 | 没有时 |
|---|---|---|
| 整数 `42`、`0xff`、`-1` | 任一整数类型或小数类型 | `I64` |
| 小数 `2.5` | `F32` 或 `F64` | `F64` |
| `"..."`、多行字符串 | `String` | `String` |
| `'x'` | `Char` | `Char` |
| `[a, b]` | `List[T]` | 由第一项决定 |
| `[]`、`none`、`Map.new()` | 期望的类型 | **推断不出，报 `X0323`** |

- 数字字面量装不下期望的类型时报 `X0321`，例如 `const a: U8 = 300`、`const b: U8 = -1`。小数不能当作整数：`const c: I64 = 2.5` 报 `X0321`。
- `const` / `var` 没写类型，就取初始值的类型。初始值的类型推断不出（`var xs = []`）报 `X0323`，要写成 `var xs: List[I64] = []`。
- 比较和运算时，一边是字面量，就按另一边的类型来理解它：`engine.fps >= 60.0` 里的 `60.0` 是 `F32`。
- lambda 的参数类型由使用它的地方决定：`items.map(|x| x * 2)` 里的 `x` 是列表元素的类型。lambda 只能作为参数传给内置方法（附录 A），不能存进变量。

---

## 3　运算

| 运算 | 两边的类型 | 结果 |
|---|---|---|
| `+` `-` `*` `/` | 同一种整数、小数或数字区分类型 | 同一类型。整数的 `/` 是整除 |
| `%` | 同一种整数或整数区分类型 | 同一类型 |
| `+` `-` | 同一种量 | 同一种量 |
| 前缀 `-` | 有符号整数、小数 | 同一类型 |
| `==` `!=` | 同一类型，并且能比较相等（3.1） | `Bool` |
| `<` `<=` `>` `>=` | 同一类型，并且能比较大小（3.1） | `Bool` |
| `and` `or` `not` | `Bool` | `Bool` |
| `a..b` `a..=b` | 同一种整数 | 范围，**只能写在 `for ... in` 后面**，写在别处报 `X0324` |

两边类型不同、或者类型不支持这种运算，报 `X0322`。不会自动转换：`I32` 和 `I64` 相加要先 `widen`。字符串不能用 `+` 连接，用插值 `"\{a}\{b}"`。

### 3.1　能比较的类型

| 能力 | 哪些类型有 | 泛型参数怎么要求 |
|---|---|---|
| 相等 `Eq` | 除了 lambda、接口、膜、线以外的所有类型（记录、选择要求每个字段都能比较） | `[T: Eq]` |
| 大小 `Order` | 整数、小数、`Char`、`String`、量、底层能比较大小的区分类型 | `[T: Order]`；有 `Order` 就有 `Eq` |
| 哈希 `Hash` | 整数、`Bool`、`Char`、`String`、`Bytes`、底层能哈希的区分类型，以及字段全都能哈希的记录、选择 | `[T: Hash]`；`Map` 的键必须能哈希 |
| JSON `Json` | 能编码成 JSON 的类型（[std.md](std.md) 9.2） | `[T: Json]`；`std.json` 的函数要求它 |

泛型参数没写约束，就不能用 `==`、`<`，也不能当 `Map` 的键，否则报 `X0322`。调用泛型函数时，实际类型不满足约束报 `X0360`。

### 3.2　插值的写法

值写进插值 `"\{x}"` 时按下表写成文本。依赖（接口、膜）、`self`、`together` 的结果整体没有文本写法，写进插值报 `X0322`（`together` 的结果可以按字段写：`\{r.a}`）。

| 类型 | 写法 |
|---|---|
| 整数 | 十进制，负数带 `-`：`42`、`-7` |
| `F32`、`F64` | 读回来不变的最短十进制写法，整数值也带小数点：`3.0`、`0.1`、`1e-7`；`nan`、`inf`、`-inf` |
| `Bool` | `true`、`false` |
| `Char` | 这个字符本身 |
| `String` | 内容本身，不加引号 |
| `Bytes` | `0x` 加每个字节两位小写十六进制数字：`0x00ff10`；空的是 `0x` |
| `Duration` | 能整除的最大单位（`ns` `us` `ms` `s` `min` `h`）：`1500ms`、`2s`、`0s` |
| `Tokens` | `2000tok` |
| `Unit` | `()` |
| `List[T]` | `[1, 2, 3]` |
| 记录 | `Point { x: 1, y: 2 }`（类型名不带模块） |
| 选择的分支、`Option`、`Result` | `circle(2.0)`、`rect(2.0, 3.0)`、`empty`、`some(5)`、`none`、`ok(1)`、`err(bad(3))` |
| 错误的并集 `A \| B` | 实际是哪个类型，就按那个类型写 |
| 区分类型 | 按底层类型写 |
| `RangeErr`、`OverBudget` | `RangeErr`、`OverBudget` |

写在 `List`、记录、选择、`Option`、`Result` 里面的字符串加双引号：`["a", "b"]`、`some("x")`；引号里的内容不转义。`Map` 写成 `{"a": 1, "b": 2}`，按插入的顺序；空的写成 `{}`。

小数的写法由标准库的原生部分实现（xir.md 12.3），其余由降级生成。

---

## 4　类型转换

规则只有一条：**数字的值绝不会被悄悄改变。**

| 写法 | 含义 | 结果类型 |
|---|---|---|
| `widen(x)` | 换成范围更大的类型，一定不丢信息；目标类型由期望的类型决定 | 目标类型 |
| `narrow[T](x)` | 换成任意数字类型 `T`，装不下或不能精确表示时返回错误 | `Result[T, RangeErr]` |
| `round(x: f)`、`floor`、`ceil`、`trunc` | 小数按指定方式取整，超出范围时返回错误。`round` 是四舍五入，正好一半时远离 0：2.5 得 3，-2.5 得 -3；`[T]` 可以省略，默认由期望的类型决定，都没有就是 `I64` | `Result[T, RangeErr]` |
| `UserId(x)` / `id.value` | 区分类型包一层 / 取出 | 见 1.2 |

`widen` 允许的方向：

| 从 | 到 |
|---|---|
| 有符号整数 | 位数更多的有符号整数；`I8` `I16` `I32` 还可以到 `F64`，`I8` `I16` 可以到 `F32` |
| 无符号整数 | 位数更多的无符号整数、位数更多的有符号整数；`U8` `U16` `U32` 还可以到 `F64`，`U8` `U16` 可以到 `F32` |
| `F32` | `F64` |

其他方向写 `widen` 报 `X0130`，要改用 `narrow`。`widen` 没有期望的类型时报 `X0323`。

---

## 5　调用

- **参数名：** 参数名必须是函数真有的参数名。参数可以按任意顺序写。缺少参数报 `X0202`，多出参数或参数名不对报 `X0203`。只有一个参数时可以不写名字（参数多于一个却没写名字的，语法分析时已报 `X0201`）。
- **泛型：** 泛型参数由参数和期望的返回类型推断，也可以写出来：`first[I64](items)`。推断不出报 `X0323`。
- **方法：** `值.名字(...)` 先找这个值的类型上用户写的方法，再找内置方法（附录 A）。都没有报 `X0330`。
- **会修改接收者的方法**（`(var p: Point)`，以及 `push` 等内置方法）只能对可以修改的值调用（第 7 节），否则报 `X0711`。
- **记录字面量** 必须给出每个字段，正好一次。缺字段或字段重复报 `X0204`。
- **不能调用的东西**（数字、记录的字段……）后面写了 `(...)`，或者把函数当作值使用，报 `X0331`。

---

## 6　`Option`、`Result`、`?`、`else`、`match`

### 6.1　`?`

| `e` 的类型 | `e?` 的类型 | 要求 |
|---|---|---|
| `Result[T, E]` | `T` | 所在函数返回 `Result[_, F]`，并且 `E` 的每个错误类型都在 `F` 里，否则报 `X0350` |
| `Option[T]` | `T` | 所在函数返回 `Option[_]` |

- 所在函数的返回类型不是 `Result` / `Option`，或者两者对不上（在返回 `Result` 的函数里对 `Option` 用 `?`），报 `X0352`。
- `e` 不是 `Result` / `Option` 报 `X0351`。
- `e ? "说明"` 只能用于 `Result`，给传出的错误附上说明，类型规则同上。
- `test` 块、工具的 `draft` 和 `apply` 块里，`?` 不受所在函数返回类型的限制：遇到错误，这个测试失败 / 这次草稿或提交失败，错误交给调用方。

### 6.2　`else`

```x
const first = names.get(0) else {
    return err(NameErr.empty)
}
const n = text.parse_int(s) else |e| {
    log("\{e}")
    return 0
}
```

- 值是 `Option[T]` 或 `Result[T, E]`，`first` 的类型是 `T`。`else |e|` 只能用于 `Result`，`e` 的类型是 `E`。
- **`else` 块不能走到结尾**，最后必须是 `return`、`fail(...)`、`break` 或 `continue`，否则报 `X0341`。

### 6.3　没处理的 `Result`

一条语句的值是 `Result`，而结果没有被用到（没有赋值、没有 `?`、没有 `match`），报 `X0353`。确实不在乎失败，也要用 `match` 写明：`err(_) => {}`。

### 6.4　`match`

- 每个分支的模式必须符合被匹配值的类型，否则报 `X0311`：分支名在被匹配的选择里不存在、带数据的分支没写括号、括号里的个数不对、字面量的类型不对。
- 单独一个名字（例如 `empty`）：被匹配值的类型有这个不带数据的分支，它就是分支，否则是一个新绑定。
- **必须处理所有情况**，否则报 `X0310`，诊断里给出一个没处理的例子，例如 `err(bad_line(_))`。选择、`Option`、`Result`、`Bool` 按分支判断；整数、字符串等要有 `_` 或一个绑定兜底。
- 各分支的值类型必须相同。`match` 用作语句时，分支的值不检查类型。
- `Result` 的错误部分有几个类型并列时，`err(...)` 里可以写其中任何一个选择的分支：`err(not_found(p))`。

---

## 7　可修改性

| 可以修改（`set`、会修改接收者的方法） | 不能修改 |
|---|---|
| `var` 局部变量；线的 `var` 字段和 `keep`；`(var p: T)` 接收者 | `const`；参数；`for` 变量；匹配里的绑定；`else \|e\|` 的 `e`；线的 `const`；依赖 |

- 对不能修改的值写 `set`（包括 `set p.x = ...`、`set xs[0] = ...`）报 `X0712`。
- 对不能修改的值调用会修改接收者的方法报 `X0711`。
- `draft` 是只读的：不能修改线的字段（`X0712`），不能有效应（`X0442`）。

### 7.1　存进线里要写 `copy`

线的 `fn`、`tool`、`act` 里，把**会占内存的值**存进线的 `var` 字段或 `keep`，必须写 `copy(值)`，否则报 `X0710`。会占内存的值：`String`、`Bytes`、`List`、`Map`，以及含有它们的记录、选择、`Option`、`Result`。

```x
set table = copy(feed.latest())
entries.insert(key: copy(key), value: copy(value))
```

- "存进"包括 `set 字段 = 值`，以及对字段调用会修改接收者的方法时传入的参数（内置的 `remove` 除外，它的参数只用来查找）。
- 值本身就是线的字段（`set a = b`，`b` 也是线的字段）时不用写。
- 值是 `none` 或者不带数据的分支（`State.idle`）时不用写：里面没有要回收的内容。
- 织入体、`during`、字段的初始值里创建的值本来就属于线的内存区，不用写 `copy`。

---

## 8　效应

### 8.1　每种调用怎么写

| 被调用的是 | 调用时必须写 | 没写报 |
|---|---|---|
| `act`（可撤销操作） | `do f(...)` | `X0440` |
| `uses fire` 的函数 | `fire f(...) compensate ...` | `X0411` |
| `uses pay` 的函数 | `pay f(...) within ...` | `X0421` |
| `uses pay, fire` 的函数 | `fire pay f(...) within ... compensate ...` | 缺哪个报哪个 |

要用 `fire` 的结果时写 `const 名字 = fire 调用 compensate ...`（N1），或者把它写成 `together` 的一项（8.4）：`const r = fire http.send(req: q)? compensate none`。名字的类型是调用的结果（写了 `?` 就是 `?` 以后的）；`compensate` 里仍然用 `it`。

反过来，`do` / `fire` / `pay` 后面跟的不是这种调用，也报同一个码。`fire` 后面可以带 `?`：`fire canvas.write_if(...)?`。`compensate` 后面的补救动作本身就是要执行的动作，不用再写 `fire`。

**`do 调用 undo 撤销动作`：** 普通函数没有现成的撤销，就在后面写上撤销时要做的事：`do audit.note(text: "已织入") undo audit.note(text: "已拆出")`。这时 `do` 后面是普通函数（不能是 `act`，也不能带 `pay` / `fire`），否则报 `X0440`。

### 8.2　在哪里可以有效应

- 函数体或工具体里有 `pay` / `fire`，签名就必须写 `uses pay` / `uses fire`，否则报 `X0441`。用 `reweave` 换线同样要写 `uses reweave`（8.6、8.7）。
- 下面这些地方不能有效应，写了报 `X0442`：

| 地方 | 不能写 |
|---|---|
| 织入体、`during` | `pay`、`fire`、`reweave` |
| `act` 的 `forward` / `backward` | `pay`、`fire`、`reweave` |
| `draft` | `do`、`pay`、`fire`、`reweave`、`<~` |
| `together` 的各项；`undo`、`compensate`、`after quiet` 的动作 | `reweave` |
| `trial`、`hold` 块，`pay` 的调用 | 换别的线的 `reweave`（8.7） |
| lambda、常量和字段的初始值、`migrate` | `do`、`pay`、`fire`、`reweave`、`<~`；lambda 和 `migrate` 里还不能有等待点：调用依赖、`wait`、`together`（W1 起，[concurrency.md](concurrency.md) 第 3 节） |
| `fn`、`tool`、`act`、`test` | `<~`（只能写在织入体和 `during` 里） |

### 8.3　`pay` 的结果

`pay f(...) within 预算` 超出预算时返回 `err(OverBudget)`，所以：

| `f` 返回 | `pay f(...) within ...` 的类型 |
|---|---|
| `Result[T, E]` | `Result[T, E \| OverBudget]` |
| 其他类型 `T` | `Result[T, OverBudget]` |

`within` 后面写一个 `Tokens`、一个 `Duration`，或者各一个，不能重复，否则报 `X0422`。

### 8.4　`together`

- 第一种写法的值是一个记录，按名字取各项：`r.a`、`r.b`。第二种写法的值是 `List[T]`，`T` 是块里表达式的类型。
- 各项不能修改块外的变量和线的字段，否则报 `X0430`：对它们写 `set`，调用会修改接收者的方法，或者调用会修改线的字段的函数（W1 起检查）。
- 各项读到的线的字段是块开始时的值（[concurrency.md](concurrency.md) 第 7 节）。
- 一项写成 `fire 调用 compensate ...` 时，类型是调用的结果（写了 `?` 就是 `?` 以后的）。没写 `?` 时，`Result` 照样放进整个块的值，不算没处理（不报 `X0353`）。所在的函数要写 `uses fire`。
- `limit` 必须是整数类型。写成字面量时必须是正数，否则报 `X0432`。运行时才知道的值不是正数，这根线断线。

### 8.5　跨等待的"先读后写"

写线的字段时，用到的值如果是在等待点之前从同一个字段读出的，报 `X0460`（警告，不阻止编译）。等待点、"同一个字段"的判断和不报的情况见 [concurrency.md](concurrency.md) 第 3、6 节。`hold` 只能写在线里，否则报 `X0029`（文法检查）。

### 8.6　换掉自己：`reweave`

```x
/// 换成新版本。
/// path: 新镜像，相对于宿主放行的目录
tool upgrade_to(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
    reweave {
        replace self with path
    }?
    return ok(())
}
```

**类型。** 路径是 `String`。表达式的类型是 `Result[Unit, upgrade.Refused]`，`Refused` 在 [`std.upgrade`](std.md) 里。只有要写出这个类型的名字、或者用 `upgrade.last_failure()` 时，才需要 `use std.upgrade`；`match` 里直接写 `err(failed(reason))` 这样的分支不需要。没处理的结果照常报 `X0353`。

**分两步。**

1. 执行到 `reweave` 时，宿主只检查新镜像并登记请求。不通过就得到 `err`，这根线不受影响。这一步不等待，不是等待点。
2. 这次调用**成功结束以后**才换，步骤见 [xir.md](xir.md) 6.3。调用的结果先交给调用方，不等换完。`keep` 按 9.5 交给新版本。

`ok(())` 只表示已登记。调用失败、被取消，或者登记它的那段 `trial`、`pay` 被撤销时，请求作废。

真正换的时候失败（新版本的织入体 `fail`、`migrate` 失败等），宿主退回旧版本。旧版本用 `upgrade.last_failure()` 读到原因，在重新执行的织入体里就能读到。所以新版本的自检写在它的织入体里就行，不通过就 `fail`。

**路径**由宿主解释：相对路径，用 `/` 分隔，从宿主放行的目录里找。宿主默认不放行；`x test` 的宿主一律拒绝。新镜像的线全名必须和自己相同，主版本可以不同。

**写在哪里。** 只能写在线的函数和工具里（工具的 `apply` 里也可以），不能写的地方见 8.2。文件顶层的函数和测试里没有 `self`，报 `X0170`。

**签名。** 直接写了 `reweave`，或者调用了 `uses reweave` 的函数，签名都要写 `uses reweave`，否则报 `X0441`。调用这种函数不用加关键字。接口的成员不能写 `uses reweave`，报 `X0443`：换线只能由写了它的那根线自己的工具发起。

### 8.7　换掉别的线

```x
/// 换上干活的线的新版本。
/// path: 新镜像，相对于宿主放行的目录
tool upgrade_worker(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
    reweave {
        replace worker with path
    }?
    return ok(())
}
```

`worker` 是这根线 `need` 的键，换的是提供它的那根线。路径、类型、签名、没处理的结果都和 8.6 一样，不同的是：

| | 换自己（8.6） | 换别的线 |
|---|---|---|
| 什么时候换 | 这次调用结束以后 | 当场，这根线继续运行 |
| `ok(())` 表示 | 已登记 | 已经换好 |
| 是不是等待点 | 不是 | 是（[concurrency.md](concurrency.md) 第 3 节），也是取消点 |
| 真正换的时候失败 | 用 `upgrade.last_failure()` 读 | `err(failed(原因))`，宿主已经退回旧版本 |

**可以写几行**，把几根线一起换掉：要么都换成，要么都不换。换掉的线的 `keep` 按 9.5 交给新版本；没换成时留在旧版本里，不丢。

**键必须是可选的接口依赖**（`need worker: Worker@1 optional`），在 `during worker` 里使用，否则报 `X0444`。必需的依赖换的时候这根线自己要跟着停，发起它的这次调用先被取消，等不到结果。膜不是线提供的，也不能换。

这里的键只是指明换谁，不是在使用依赖，所以写在 `during` 外面不报 `X0451`。

**写在哪里。** 8.6 不能写的地方都不能写。另外 `trial`、`hold` 块和 `pay` 的调用里也不能写，也不能在那里调用会换别的线的函数，否则报 `X0442`：这些地方等待时不让出执行权，而换线要等 `during` 退出，会互相等死。

**宿主会拒绝的情况。** 宿主默认不放行。新版本要的权限变多时（能联网的地址、能写的共享内存、新的依赖等），宿主可以要求人同意，没有得到同意是 `err(rejected)`。下面几种是 `err(conflict(原因))`：

- 这个依赖现在没有线提供，或者提供它的在另一台机器上（[remote.md](remote.md)）；
- 这根线必需的另一个依赖又依赖被换的线，换的时候这根线照样要停；
- 发起它的调用来自 HTTP 请求或者远程调用：换线要先等这些请求做完，而这个请求又在等换线。先答复请求，再由线的循环去换；
- 装配检查不通过，或者 `keep` 的结构变了又没有对应的 `migrate`（同 8.6）。

等的时候这次调用被取消：还没开始换，请求作废；已经开始，就换完或者退回，不会停在一半。

---

## 9　线

### 9.1　依赖

- `need x: 接口@N` 的 `x` 是这个接口的句柄，`x.成员(...)` 调用接口的成员。`need x: 膜@N` 的 `x.字段` 是膜的字段。
- **句柄只能用来访问成员和字段**：`x.成员(...)`、`x.字段`、`x.字段 <~ 值`，以及写在 `during x` 的路径里。把 `x` 本身当作值——赋给常量或变量、作为参数、放进列表或记录、作为返回值——报 `X0453`；写进插值报 `X0322`（3.2）。所以句柄不会交给别的线、不会放进 `keep`，依赖撤走以后也不会还被留着。
- **可选依赖（`optional`）只能在 `during x { }` 里使用**，在别处使用报 `X0451`。依赖来去时，只有对应的 `during` 块生效或撤销。

### 9.2　`provide`

`provide key = self` 交出这根线，作为 `give key: 接口@N` 的实现。这根线必须实现接口的每个成员，否则报 `X0450`：

- 接口的 `fn` 由线里同名的 `fn` 或 `tool` 实现，接口的 `act` 由同名的 `act` 实现；
- 参数的名字、类型、顺序，返回类型，`uses`，`commutes`，都必须和接口的声明一致。

`provide` 右边只能写 `self`。

### 9.3　膜

膜是别的程序（Go、C、Python……）开放的一块共享内存。`membrane` 声明写出这块内存的名字（`from shared`），以及其中每个字段的类型、偏移和权限（grammar.md 5.7）。

**字段的类型**只能是没有指针、没有标签的值，别的语言按同样的字节就能读写：

- `Bool`、`I8` … `I64`、`U8` … `U64`、`F32`、`F64`；
- 底层是这些类型的区分类型；
- 字段都是这些类型（或这样的记录）的记录，包括泛型记录的实例。

布局按 xir.md 第 3 节：整数、小数是本机字节序；`Bool` 占 1 字节；记录按声明顺序、每个字段按自己的对齐放，和 C 的结构体相同。其他类型（`String`、`Bytes`、`List`、`Map`、`Option`、`Result`、选择、`Char`、`Duration`、`Tokens` 等）报 `X0612`。字段的类型和区分类型的底层类型上都不能写范围、长度限制（开放内存的程序不知道这些限制），同样报 `X0612`。

**偏移**：`at` 是字段在这块内存里的字节偏移，写法同整数字面量（十进制、`0x`、`0b`，可以带 `_`，grammar.md 2.5）。偏移必须是字段类型对齐的整数倍（`X0613`）；两个字段占的字节 `[at, at + 大小)` 不能重叠（`X0614`）。字段可以不按偏移的顺序写，中间可以有空隙。这块内存有多大编译器不知道：宿主打开它时检查每个字段都在里面（xir.md 7.4）。

**读**：`x.字段` 每次求值都读一次当前的值（复制一份）。外部程序随时可能改它，所以两次读到的可能不同；要用同一个值就先存进 `const`。读记录字段时一次复制整个记录。

- 整数、小数、`Bool` 字段（以及底层是它们的区分类型）一次读写都是完整的，不会读到一半新一半旧；
- 记录字段不保证这一点。外部程序同时在写时，可能读到新旧混合的记录。需要一组一致的值时，由双方用一个序号字段自己协调；
- 外部程序在 `Bool` 字段里写了 `0` 以外的值，读出来都是 `true`。

**写**：只能用 `<~`，并且一次写整个字段。

- 用 `set` 修改膜的字段，或者 `<~` 的目标不是膜的字段（包括字段里面的部分，例如 `x.pos.x <~ 1.0`；要写成 `x.pos <~ Vec2 { x: 1.0, y: x.pos.y }`），报 `X0611`；
- 字段是 `read`（只读）时，`<~` 报 `X0610`；
- `write` 的字段同一时刻只能有一根线写（独占），`write layered` 的字段可以多根线各压一层。织入时的占用检查（`X0820`）、拆出时的复原和漂移检查由宿主负责（xir.md 7.4）。

**等字段变化**（I2）：

```x
var last: U32 = 0

/// 等下一个任务，最多等 `limit`。
tool next_task(limit: Duration) -> Result[U32, OverBudget] {
    set last = (wait ide.seq != last within limit)?
    return ok(last)
}
```

`wait 膜.字段 != 旧值` 等到这个字段的值和 `旧值` 不一样，**值是新读到的那一个**，类型和字段相同。规则：

- 开始等的时候就已经不一样，立刻返回。所以"先读、再等"之间发生的写入不会漏掉。
- 后面可以加 `within 时长`，这时类型是 `Result[T, OverBudget]`，到时间还没变就是 `err(OverBudget)`。时长是 0 或负数时只看一眼。
- 连续写几次可能只醒一次，读到的是最新的值；改了又改回去，可能看不到。所以对方每次写完都要让一个**序号字段**加一，等的是序号，不是内容。
- 左边只能直接写膜的字段（`依赖.字段`），类型是整数、小数、`Bool`，或者底层是它们的区分类型，否则报 `X0615`。记录不行：可能只写了一半。小数按位比较：`NaN` 等于同样的 `NaN`，`0.0` 和 `-0.0` 不同。
- 它是等待点（[concurrency.md](concurrency.md) 第 3 节），等待时交出执行权；能写在哪里和 `wait 时长` 一样。不用结果时可以单独写一行。

等别的条件时，用返回的新值接着判断，不要另外再读一次：

```x
var now = ide.seq
while now < 3 {
    set now = wait ide.seq != now
}
```

**膜的来去**（I2）。膜和别的依赖一样，可以在，也可以不在（9.1）：开放内存的程序还没启动时，线等着；写了 `optional` 时线照常织入，`during` 不进入。程序启动、开放了这块内存，线才激活，`during` 才进入；它关闭或退出时，线停用，`during` 退出，和接口依赖离开时一样。它再启动，就再激活一次：`var` 重新求初始值，`keep` 保留。细节见 xir.md 7.4。

### 9.4　工具：`draft` 与 `apply`

```x
tool brighten(by: U8 in 1..=128) -> Preview[Snapshot[Gray8]] uses fire {
    draft {
        const src = canvas.read()
        return Snapshot { value: brighter(src.value, by: by), rev: src.rev }
    }
    apply(result) {
        fire canvas.write_if(rev: result.rev, pixels: result.value)?
            compensate none
    }
}
```

- 有 `draft` 的工具，返回类型必须是 `Preview[T]`；返回 `Preview[T]` 的工具，必须有 `draft` 和 `apply`。否则报 `X0407`。
- `draft` 块用 `return` 交出草稿，类型是 `T`。`apply(x)` 里的 `x` 就是这一份草稿，类型也是 `T`。
- `apply` 里的效应照常要求签名写 `uses`。

### 9.5　`keep` 与 `migrate`

`keep`、`var` 字段、`const` 的初始值要符合写出的类型。

**`var` 和 `keep` 的区别。** 每次激活（第一次织入，或者依赖离开后又回来）开始时，`var` 都重新求初始值；`keep` 只在第一次求，以后一直保留：依赖离开再回来时保留，换成新版本的线时也交接过去。拆出以后再织入是一根新的线，不保留。

**换线时怎样交接。** 新版本的每个 `keep` 按名字找旧版本的 `keep`：

- 旧版本没有这个名字：照常求初始值。旧版本有、新版本没有的 `keep` 不再要。
- 两边的类型**结构相同**：值原样带过去。结构相同是指字段（选择的分支）的名字、顺序、类型都相同，逐层比较。类型自己的名字不算：记录、选择改了名或者换了模块，仍然算相同。区分类型按它的底层类型比较。
- 结构不同：用这个 `keep` 的、来源结构和旧版本相同的 `migrate` 换算。没有这样的 `migrate`，换线在动手之前就被拒绝，旧版本照常运行。
- 交接来的值要满足新版本写的限制（1.3），不满足时换线失败，退回旧版本。

**交接的是撤销以后的值。** 换线时旧版本的效应照常撤销，`act` 的 `backward` 对 `keep` 的修改也一起撤销，然后才取 `keep` 的值。这样 `keep` 和外界保持一致：织入体里用 `act` 改的部分随 `act` 一起撤销，再由新版本的织入体重做；工具里直接 `set` 的部分保留下来。

**关掉宿主以后。** 宿主可以有一个存数据的目录（`xhost --state 目录`）。没有时，宿主关掉 `keep` 就没有了。有这个目录时：

- 一次调用成功以后，改过的 `keep` 很快存进目录。正常关掉时，先照常撤销效应，再存撤销以后的值，和换线时一样。
- 下次用同一个目录启动，同一个线全名的线接着用存下的值，规则和换线时的交接完全相同，结构变了同样要写 `migrate`。
- 存下的值读不出来，或者接不上（结构不同又没有 `migrate`、不满足限制）：这根线不启动，原因告诉启动它的人，存下的数据保持原样，不会用初始值盖掉。
- 宿主被强行结束（断电、结束进程）时，留下的是最后一次存下的值，`act` 对 `keep` 的修改没有撤销。织入体里用 `act` 改 `keep` 的线要能接受这一点。几根线的数据各存各的，强行结束时不保证是同一时刻的，所以要一起变的数据放在同一根线里。

目录里的内容不加密，`keep` 里不要放 key 和密码。

**`migrate 名字 from 旧类型 as old { ... }`：**

- `名字` 必须是这根线的一个 `keep`，否则报 `X0412`。
- `旧类型` 写在当前源码里，结构要和旧版本的 `keep` 相同。通常把旧版本的记录留下来，改个名字，例如 `record StateV1`。
- `old` 的类型就是 `旧类型`，照常检查。`migrate` 必须返回 `keep` 现在的类型。
- 来源类型和 `keep` 现在的类型相同，或者同一个 `keep` 有两个来源类型相同的 `migrate`，报 `X0413`。类型名字不同、结构却相同的，降级时报 `X1103`。
- 同一个 `keep` 可以有几个来源不同的 `migrate`，用来从更早的版本直接迁移。不会一步一步连着迁移。
- `migrate` 在新版本织入之前执行，所以不能用线的 `var`、`keep`、`fn`、`act`、`tool`、依赖和 `self`（`X0414`）；线的常量和模块里的函数可以用。不能有效应（8.2）和等待点（`X0442`）。可以 `fail`，这时换线失败，退回旧版本。

```x
/// 第 1 版的状态：只用来迁移。
record StateV1 {
    value: I64
}

/// 现在的状态。
record State {
    value: I64
    hits: I64
}

/// 计数器。
strand Counter @2 {
    keep state: State = State { value: 0, hits: 0 }

    migrate state from StateV1 as old {
        return State { value: old.value, hits: 0 }
    }
}
```

运行时怎样交接见 [xir.md](xir.md) 6.3。

---

## 10　返回与跳转

- 有返回类型（不是 `Unit`）的函数、工具、`act` 的 `forward`、`draft`、`migrate`，必须在每条路径上 `return` 或 `fail`，否则报 `X0340`。
- `return` 的值要符合返回类型：返回 `Unit` 的地方 `return` 不能带值，其他地方必须带值，否则报 `X0320`。
- `break`、`continue` 只能写在 `for` / `while` 里，否则报 `X0342`。
- `if`、`while`、`require`、`expect` 的条件必须是 `Bool`；`wait` 后面必须是 `Duration`；`for x in e` 的 `e` 必须是 `List` 或范围。不符合都报 `X0320`。

---

## 11　预置的值

| 名字 | 签名 |
|---|---|
| `some` | `some[T](value: T) -> Option[T]` |
| `none` | `Option[T]` 的空值，`T` 由期望的类型决定 |
| `ok` | `ok[T, E](value: T) -> Result[T, E]` |
| `err` | `err[T, E](error: E) -> Result[T, E]` |
| `log` | `log(text: String)` |
| `fail` | `fail(reason: String)`：断线，不会返回 |
| `copy` | `copy[T](value: T) -> T`：见 7.1 |
| `widen` `narrow` `round` `floor` `ceil` `trunc` | 见第 4 节 |

预置类型 `RangeErr`、`OverBudget` 没有可以访问的字段，可以写进插值 `"\{e}"`，也可以用 `==` 比较。

---

## 12　暂不检查

| 内容 | 什么时候做 |
|---|---|
| 泛型的单态化 | 降级（M3） |
| `<~` 的占用、没写 `commutes` 的 `act` 的独占（`X0820`、`X0821`） | 织入时由运行时检查 |
| 范围和长度限制里的字面量 | 运行时检查（1.3） |
| `match` 里永远走不到的分支 | 以后加警告 |
| 跨等待的"先读后写"（`X0460`）；`together` 的项经由调用的函数修改字段（`X0430`）；lambda 里的等待点（`X0442`）；`hold` 的位置（`X0029`） | W1.6 |

---

## 附录 A　内置方法

`[var]` 表示会修改接收者。

**`List[T]`**

| 方法 | 结果 |
|---|---|
| `len()` | `I64` |
| `is_empty()` | `Bool` |
| `get(index: I64)` | `Option[T]` |
| `first()`、`last()` | `Option[T]` |
| `contains(item: T)`（`T: Eq`） | `Bool` |
| `map(f)`：`f` 是 `\|T\| U` | `List[U]` |
| `flat_map(f)`：`f` 是 `\|T\| List[U]` | `List[U]`：各项得到的列表接成一个 |
| `filter(f)`、`any(f)`、`all(f)`：`f` 是 `\|T\| Bool` | `List[T]`、`Bool`、`Bool` |
| `find(f)`、`position(f)`、`count(f)`：`f` 是 `\|T\| Bool` | `Option[T]`（第一个符合的）、`Option[I64]`（它的位置）、`I64`（有几个符合） |
| `take(n: I64)`、`skip(n: I64)` | `List[T]`：前 `n` 项；去掉前 `n` 项以后剩下的 |
| `reversed()` | `List[T]` |
| `sorted()`（`T: Order`） | `List[T]` |
| `sorted_by(f)`：`f` 是 `\|T\| K`（`K: Order`） | `List[T]`：按 `f` 的结果从小到大排 |
| `min()`、`max()`（`T: Order`） | `Option[T]` |
| `min_by(f)`、`max_by(f)`：`f` 是 `\|T\| K`（`K: Order`） | `Option[T]`：`f` 的结果最小、最大的那一项 |
| `sum()`（`T` 能用 `+` 相加） | `T`：全部加起来，空列表是 0 |
| `group_by(f)`：`f` 是 `\|T\| K`（`K: Hash`） | `Map[K, List[T]]`：`f` 的结果相同的放在一起 |
| `fold(start: U, f)`：`f` 是 `\|U, T\| U` | `U`：从 `start` 开始，依次和每一项合并 |
| `push(item: T)` [var] | `Unit` |
| `pop()` [var] | `Option[T]` |
| `insert(index: I64, item: T)` [var] | `Unit` |
| `remove(index: I64)` [var] | `Option[T]` |
| `clear()` [var] | `Unit` |

`xs[i]` 取第 `i` 项（`i` 是 `I64`），越界时断线；不确定是否越界，用 `get`。

`insert` 把新的一项放在第 `index` 项之前，`index` 等于 `len()` 时放在最后；是负数或者大于 `len()` 时断线。`sorted`、`sorted_by` 返回从小到大排好的新列表，相等的项保持原来的先后，原来的列表不变。所以要先按甲、甲相同再按乙排，就先排乙再排甲：`xs.sorted_by(|x| x.乙).sorted_by(|x| x.甲)`。从大到小排：数字用 `sorted_by(|x| -x.amount)`，别的用 `.reversed()`（相等的项也会反过来）。

- `take`、`skip` 的 `n` 小于 0 时当作 0，大于长度时当作长度，不会断线。
- `min`、`max`、`min_by`、`max_by` 有几项一样时取最前面的；空列表是 `none`。
- `sum` 溢出时断线，和 `+` 一样。合计某个字段：`xs.map(|x| x.amount).sum()`。
- `group_by` 的键按第一次出现的先后排，每组里保持原来的先后。
- `fold` 有两个参数，要写名字：`xs.fold(start: "", f: |s, x| "\{s}\{x.name} ")`。
- `sorted_by`、`min_by`、`max_by`、`group_by` 的 `f` 对每一项正好执行一次；`find`、`position`、`any`、`all` 有了结果就停。

**`Map[K, V]`**（`K: Hash`）：`Map.new()` 建一个空表，类型由期望的类型决定。

- **各项按插入的顺序排列**，`keys()`、`values()`、插值和 JSON 编码都用这个顺序。对已有的键 `insert` 只换掉值，位置不变；`remove` 以后再 `insert` 排到最后。
- 两个映射相等：键相同，每个键的值也相等；和顺序无关。
- `get`、`contains`、`insert` 的时间和项数无关；`remove` 要把后面的项前移，时间和项数成正比。工具参数、RPC 传进来的映射没有索引（xir.md 3.6），`get`、`contains` 逐项比较；项很多又要反复查时，先 `var m = 参数` 复制一份。

| 方法 | 结果 |
|---|---|
| `len()`、`is_empty()` | `I64`、`Bool` |
| `get(key: K)` | `Option[V]` |
| `contains(key: K)` | `Bool` |
| `keys()`、`values()` | `List[K]`、`List[V]` |
| `insert(key: K, value: V)` [var] | `Unit` |
| `remove(key: K)` [var] | `Option[V]` |
| `clear()` [var] | `Unit` |

**`String`**

| 方法 | 结果 |
|---|---|
| `len()` | `I64`（字节数） |
| `is_empty()` | `Bool` |
| `chars()` | `List[Char]` |
| `bytes()` | `Bytes` |
| `split(sep: String)` | `List[String]` |
| `contains(part: String)`、`starts_with(prefix: String)`、`ends_with(suffix: String)` | `Bool` |
| `trim()`、`upper()`、`lower()` | `String` |

**`Bytes`**：不可变。`Bytes.of(items: List[U8])` 由一个个字节组成，`Bytes.join(parts: List[Bytes])` 把几段接成一段。

| 方法 | 结果 |
|---|---|
| `len()`、`is_empty()` | `I64`、`Bool` |
| `get(index: I64)` | `Option[U8]` |
| `slice(start: I64, end: I64)` | `Bytes`：第 `start` 到 `end`（不含）个字节，超出范围的部分忽略。不复制内容 |
| `find(part: Bytes)` | `Option[I64]`：第一次出现的位置；找空的一段是 0 |
| `list()` | `List[U8]` |

拼很长的结果时，先 `push` 进 `List[U8]`，最后 `Bytes.of`；在循环里 `Bytes.join` 每次都要整段复制。和文字互相转换用文字的 `bytes()`，以及 `text.decode`、`text.decode_lossy`（[std.md](std.md)）。

**`Option[T]`**：`is_some()`、`is_none()` → `Bool`；`unwrap_or(default: T)` → `T`。

**`Result[T, E]`**：`is_ok()`、`is_err()` → `Bool`；`unwrap_or(default: T)` → `T`。
