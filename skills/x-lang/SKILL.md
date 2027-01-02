---
name: x-lang
description: 写、改、调试 X 语言（X language，xloomai）的代码：.x 源文件、_test.x 测试、x.pack 包清单，以及 x check / x test / x build 报的 X0xxx 诊断。只要任务里出现 .x 文件、strand（线）、tool、weave、x.pack、“用 X 写一个应用 / agent / 工具”，或者粘贴了 X 的编译错误，就先读这份 skill 再动手。X 是新语言，训练数据里没有，凭 Rust、Go、TypeScript 的印象写一定编译不过。
---

# 写 X 代码

X 是静态强类型、编译成机器码的语言，专门用来写 agent 应用。**它不在你的训练数据里。** 语法看着像 Rust 或 TypeScript，规则却不同，所以拿不准时查这份手册，不要猜；手册里没写的功能，就当它不存在。

## 1　工作流程

```text
写文件 → x check . --fix → 按剩下的诊断改 → x fmt . → x test . → x run . 工具 名字=值
```

- **每写完一个文件就 `x check . --fix`**，不要攒到最后。`--fix` 会把能机械改的（`let`、`+=`、分号、`None`、`xs.length` 之类）直接改进文件，并列出改了哪几行；接着改文件前先看这几行现在的样子。诊断都带行号，多数还有“提示”，照提示改通常一次就对。
- 用 `x explain X0320` 看英文说明和示例，加 `--json` 可读取 `wrong`、`right` 数组。
- 先改语法错误（X00xx、X02xx、X03 开头的 X0301/X0302）。只要包里还有语法错误，名字和类型就不检查，改完才会冒出后面的错误。
- 布局错误 X0012 每个文件只报第一个，常见原因是上面少写或多写了大括号。
- 应用一律建成一个**包**：目录里放 `x.pack`，同目录的 `.x` 文件互相可见，不用引入。

## 2　一个完整的例子

先通读这个例子，它覆盖了最常用的写法。

```pack todo/x.pack
pack todo @0.1.0
/// 待办清单。
```

```x todo/todo.x
use std.text

/// 一条待办。
pub record Task {
    /// 编号，从 1 开始。
    id: I64
    /// 要做什么。
    title: String
    /// 做完了没有。
    done: Bool
}

/// 待办清单出的错。
pub choice TodoErr {
    /// 标题是空的。
    empty_title
    /// 没有这个编号。
    not_found(id: I64)
}

/// 待办清单：添加、完成、查看。
strand Todo @1 {
    keep tasks: List[Task] = []
    keep next_id: I64 = 1

    /// 添加一条待办，返回它的编号。
    /// title: 要做什么
    tool add(title: String len 1..=200) -> Result[I64, TodoErr] {
        const clean = title.trim()
        if clean.is_empty() {
            return err(TodoErr.empty_title)
        }
        const id = next_id
        tasks.push(copy(Task { id: id, title: clean, done: false }))
        set next_id = id + 1
        return ok(id)
    }

    /// 把一条待办标成做完。
    /// id: 待办的编号
    tool finish(id: I64) -> Result[Unit, TodoErr] {
        for i in 0..tasks.len() {
            if tasks[i].id == id {
                set tasks[i].done = true
                return ok(())
            }
        }
        return err(TodoErr.not_found(id: id))
    }

    /// 还没做完的待办，每行一条。
    tool pending() -> String {
        const open = tasks.filter(|t| not t.done)
        return text.join(parts: open.map(|t| "\{t.id}. \{t.title}"), sep: "\n")
    }
}
```

```x todo/todo_test.x
test "添加、完成、查看" {
    const todo = weave Todo
    expect todo.add("买菜") == ok(1)
    expect todo.add("写信") == ok(2)
    expect todo.finish(1) == ok(())
    expect todo.pending() == "2. 写信"
}

test "出错的情况" {
    const todo = weave Todo
    expect todo.add("  ") == err(TodoErr.empty_title)
    expect todo.finish(9) == err(TodoErr.not_found(id: 9))
}
```

要点：`strand`（线）是运行单元，相当于一个服务；`tool` 是给模型和用户调用的工具；`keep` 是会保留的状态；`copy` 是把值存进线里时必须写的；`///` 是文档注释，会变成给模型看的工具说明。

## 3　最容易写错的地方

左边是别的语言的习惯，右边是 X 的写法。写完代码后对照这张表检查一遍。

| 习惯 | X 里 |
|---|---|
| `let x = 1`、`x := 1` | 不变的写 `const x = 1`，会变的写 `var x = 1` |
| `x = 2`、`x += 1`、`i++` | `set x = 2`、`set x = x + 1`。没有 `+=`、`++` |
| `f(1, 2)` | 参数有两个以上时**每个都写名字**：`f(a: 1, b: 2)`；只有一个时可以省 |
| `a + b * c` | 加减和乘除不能混着写，要加括号：`a + (b * c)` |
| `a & b \| c`、`1 << n + 1` | 位运算 `&` `\|` `^` `~` `<<` `>>` 都有，混用要加括号：`(a & b) \| c`、`1 << (n + 1)`。没有 `&=`、`<<=` |
| `a ** 3`、`abs(n)`、依赖溢出绕回 | `a.pow(3)`、`n.abs()`；绕回写 `a.wrapping_add(b)`，只留低位写 `wrap_to[U8](x)` |
| `a && b \|\| c`、`!a` | `(a and b) or c`、`not a`。`and` 和 `or` 混用也要加括号 |
| `"a" + b` | 只能插值：`"a\{b}"` |
| `"\{m.get("k")}"` | 插值里不能再有字符串，先 `const v = ...` 再插 |
| `a ? b : c` | `if a { b } else { c }`，必须有 `else`，每个分支正好一个表达式 |
| `if let`、`while let` | 对 `Option` 写 `if const x = value {` 或 `while const x = xs.pop() {`，块里用只读的 `x` |
| `if a { return 1 }` 写一行 | 一行只写一件事，大括号里必须换行 |
| `s`（换行）`.trim()` | 不能在 `.` 前换行。拆成几个 `const`，或写在一行里 |
| 用 `m[k].unwrap_or(0)` 处理缺少的键 | `m[k]` 直接取值，键不在会断线。写 `m.get(k).unwrap_or(0)` |
| `null`、`undefined` | `Option[T]`：`some(x)`、`none` |
| `throw`、`try/catch` | `Result[T, E]`：`ok(x)`、`err(e)`，用 `?` 往外传 |
| 元组 `(a, b)` | 没有。定义一个 `record` |
| 默认参数、重载、可变参数 | 都没有 |
| `class` | 数据用 `record` 加方法，有状态的服务用 `strand` |
| 把函数或 lambda 存进变量、传给自己的函数 | 不行。lambda 只能直接写在 `map`、`filter`、`sorted_by`、`group_by` 这些列表方法的括号里（全部见 `references/stdlib.md` 第 2 节），主体是一个表达式 |
| 循环里改外面的变量用 lambda | 用 `for` 循环 |
| `x as i64` | 变大用 `widen(x)`，可能装不下用 `narrow[U8](x)`，得到 `Result` |
| `println` | `log("...")` |
| 分号 | 没有 |
| 名字用中文 | 只能是英文字母、数字、下划线；中文写在字符串和注释里 |
| `pub tool`、线里写 `pub fn` | 线的成员都不写 `pub`。工具本来就公开；给别的线用的函数写进接口，用 `give` 提供 |

按条件得到一个值：

```x
fn shipping(member: Bool, total: I64) -> I64 {
    return if member or total >= 9900 { 0 } else { 800 }
}
```

另外有几条和命名有关，很容易撞上：

- **不许遮蔽。** 新名字不能和已经看得见的任何名字相同，包括 `use` 进来的模块。写了 `use std.text`，就不能再有叫 `text` 的参数或变量（X0173）。`json`、`time`、`date`、`random`、`hash`、`csv`、`net`、`math`、`log`、`copy`、`round` 也一样。常用的避让名：`body`、`content`、`input`。线里的参数和局部变量也不能和这根线的字段、工具、依赖同名：有 `var count`，参数就叫 `amount` 或 `new_count`。线的字段、工具也别和 `use` 进来的模块同名，否则在线里就用不到那个模块了。只有记录的字段、选择的分支不受限制。
- **没用到的局部名字是错误**（X0174），没用到的 `use` 也是（X0162）。`match` 里不需要的绑定写 `_`；`for i in 0..3` 的 `i` 不用也没关系。名字不能以 `_` 开头。
- **这些常见单词是关键字，不能当名字**：`act after and apply as backward break choice commutes compensate const continue distinct do draft during else expect false fire fn for forward from give hold if in interface keep match membrane migrate need not optional or otherwise pay provide pub record require return reweave self set strand test together tool trial true undo unweave use uses var view wait weave while within`。最常误用的是 `from`、`test`、`tool`、`record`、`view`、`match`、`need`、`wait`。
- 类型用 `UpperCamel`，其他一律 `snake_case`，选择的分支也是（`not_found`）。

## 4　基础语法

### 变量、循环、字符串

```x 语句
const name = "小明"
var count = 0
for i in 0..10 {
    set count = count + i
}
for part in "a,b".split(",") {
    log("\{part} 有 \{part.len()} 个字节")
}
while count > 0 {
    set count = count - 7
    if count < 3 {
        break
    }
}
if count == 0 {
    log("\{name} 做完了")
} else if count < 0 {
    log("多减了")
} else {
    log("还剩 \{count}")
}
const poem =
    \\第一行，原样保留，"引号"不用转义
    \\第二行
log(poem)
```

- 字面量还有 `1_000_000`、`0xff`、`0b1010`、`1.5e-3`、字符 `'x'`（类型 `Char`）。整数字面量默认 `I64`，小数默认 `F64`；空列表、空表要写类型：`var xs: List[String] = []`、`var m: Map[String, I64] = Map.new()`。
- 时长和 token 数是单独的类型：`100ms`、`1.5s`、`30min`、`2h`、`2000tok`，不能和普通数字混用，也不能乘除。要把毫秒数 `n` 变成时长，写 `time.from_ns(n * 1_000_000)`。
- 什么值都能直接插值，不用转成文字：小数带小数点（`3.0`），时长是 `1500ms`，列表是 `["a", "b"]`，选择是 `not_found(3)`、`some("x")`。
- 转义有 `\n \t \r \0 \\ \" \'`、`\u{1F600}` 和插值 `\{...}`。普通的大括号不用转义，所以 JSON 文本里只要转义引号。
- 循环里接长文字写 `set out = "\{out}\{line}\n"`，把自己写在最前面，几万行也不慢。写成 `"\{line}\{out}"` 每次都要整段复制。
- 列表、映射、记录都是值：`const a = xs` 以后改 `xs`，`a` 不变；传给函数的、`for` 正在遍历的也一样，不用先复制。
- `set m[k] = v` 新增或替换，已有项可直接 `m[k].push(x)`。计数用 `m.update(key: k, start: 0, f: |n| n + 1)`。会等待的 `var` 方法不能直接改线字段集合中的项，先等再改。
- 往映射里的列表加东西，直接写 `m[k].push(v)`。取出来、改好、再 `insert` 回去，每次都要复制整个列表，列表长了会很慢。
- `for i, x in xs` 从 0 编号，`for k, v in m` 按插入顺序遍历原表。不需要的名字写 `_`。`(0..10).reversed() step 2` 依次取 9、7、5、3、1，步长必须为正。`outer: for` 和 `outer: while` 里可以 `break outer` 或 `continue outer`。`xs[i]` 越界会让程序停下，拿不准用 `xs.get(i)`。
- `String.len()` 是**字节数**，一个汉字 3 个字节；要字符数用 `s.chars().len()`。

### 函数、记录、选择

```x
use std.math

/// 平面上的点。
pub record Point {
    x: F64
    y: F64
}

/// 图形。
pub choice Shape {
    circle(center: Point, radius: F64)
    rect(w: F64, h: F64)
    empty
}

/// 用户编号，不会和普通整数混用。
pub distinct UserId = U64

/// 原点。
pub fn Point.origin() -> Point {
    return Point { x: 0.0, y: 0.0 }
}

/// 到另一个点的距离。
pub fn (p: Point) dist(to: Point) -> F64 {
    const dx = p.x - to.x
    const dy = p.y - to.y
    return math.sqrt((dx * dx) + (dy * dy))
}

/// 平移。
pub fn (var p: Point) shift(dx: F64, dy: F64) {
    set p.x = p.x + dx
    set p.y = p.y + dy
}

fn area(s: Shape) -> F64 {
    return match s {
        circle(_, r) => math.pi * (r * r)
        rect(w, h) => w * h
        empty => 0.0
    }
}

fn largest[T: Order](items: List[T]) -> Option[T] {
    var best = items.first()?
    for item in items {
        if item > best {
            set best = item
        }
    }
    return some(best)
}

fn demo() -> String {
    var p = Point.origin()
    p.shift(dx: 3.0, dy: 4.0)
    const id = UserId(7)
    const total = area(Shape.rect(w: 2.0, h: 3.0)) + area(Shape.empty)
    const top = largest([3, 9, 2]).unwrap_or(0)
    return "\{p.dist(Point.origin())} \{id.value} \{total} \{top}"
}
```

- `private balance: I64` 只允许声明记录的模块读写和构造。外面用函数拿值，用 `Account { name, .. }` 取公开字段。插值仍会显示，不保密。这种记录没有 `Json`，不用作工具参数、结果或远程接口数据。
- `Color.all()` 按声明次序列出无泛型、各分支都不带数据的选择，分支名 `all` 优先。每一部分都有 `Order` 时，记录逐字段比，选择先比分支，再比内容。列表和字节串逐项比。`false < true`，`none` 在前，复合值中的 NaN 在后。`BigInt`、`Decimal` 用 `a.compare(b) < 0`。
- `record R` 中写 `n: I64 = 1` 后，`R {}` 可以省略 `n`。没有默认值的字段仍要写全，包括 `Option`。泛型参数参与字段类型时，默认值限 `none`、`[]`、`Map.new()`。
- `Style { width: 2.0, ..old }` 先取同类型旧值，再按声明次序算明写的字段，其余沿用旧值。函数体内用 `const Style { color, width: w, .. } = style` 拆开。可能匹配失败时用 `match`。
- `json.decode`、`json.decode_strict` 在字段缺失时用默认值，显式 `null` 不算缺失。智能体传给工具的记录仍要写出有默认值的字段。
- 数的范围写 `I64 in 1..=99`，文字、列表的长度写 `String len 1..=50`、`List[T] len 0..=20`。字段、参数、返回值、`const`/`var`/`keep` 都能写。做值、`set`、`push` 时检查，不满足就断线；外来的数据先判断，或者用 `json.decode`（超出范围返回 `err`）。
- 造分支时写类型名（`Shape.empty`），在 `match` 里只写分支名（`empty`）。
- `match` 的模式还有：一段 `1..10`、`'a'..='z'`（只能是整数、字符，两头都写）；并列 `"y" | "yes"`；条件 `n if n > 9 => ...`；记录 `Point { x: 0, y, .. }`（没写全字段就要写 `..`）；列表 `[]`、`[a, b]`、`[first, ..rest]`、`[.., last]`。带条件的分支不算处理完。

```x
fn classify(c: Char) -> String {
    return match c {
        'a'..='z' | 'A'..='Z' | '_' => "word"
        '0'..='9' => "digit"
        _ => "other"
    }
}

fn command(args: List[String]) -> Result[String, String] {
    return match args {
        ["add", name] if not name.is_empty() => ok("add \{name}")
        ["list", ..rest] => ok("list \{rest.len()}")
        [] => err("no command")
        [other, ..] => err("unknown command: \{other}")
    }
}
```

- 有返回类型的函数，每条路都要 `return` 或 `fail("原因")`。`while true { ... }` 后面也要补一行 `fail("走不到这里")`。
- 泛型约束只有 `Eq`、`Order`、`Hash`、`Json`。
- `use` 写在文件最前面，引入的是模块，不是模块里的名字：`use std.text` 以后写 `text.join(...)`。同一个目录的文件不用引入；子目录写 `use 包名.子目录`，可以加 `as 别名`。
- 方法只能给本模块自己定义的类型加，不能给 `String`、`List` 加。

### 包含自己的类型

```x
record Node {
    value: I64
    next: Option[Node]
}

fn pair() -> Node {
    const last = Node { value: 2, next: none }
    return Node { value: 1, next: some(last) }
}
```

记录和选择都能包含自己，也能互相包含。必须有办法结束，例如上面的 `none`、没有子树的数字分支或空列表。要求一直有下一个节点会报 X0326。仍按值复制。长序列优先用 `List`。线字段按声明顺序求初值，直接或通过函数用到自己或后面的字段会报 X0332。

### 出错怎么处理

```x
use std.text

choice ParseErr {
    empty
    bad_number(line: I64)
}

choice RangeProblem {
    too_big(value: I64)
}

fn parse_line(s: String, line: I64) -> Result[I64, ParseErr] {
    if s.trim().is_empty() {
        return err(ParseErr.empty)
    }
    const n = text.parse_int(s.trim()) else {
        return err(ParseErr.bad_number(line: line))
    }
    return ok(n)
}

fn sum(input: String) -> Result[I64, ParseErr | RangeProblem] {
    var total = 0
    var line = 0
    for s in text.lines(input) {
        set line = line + 1
        set total = total + parse_line(s: s, line: line)?
    }
    if total > 1000 {
        return err(RangeProblem.too_big(value: total))
    }
    return ok(total)
}

fn show(input: String) -> String {
    return match sum(input) {
        ok(n) => "合计 \{n}"
        err(bad_number(line)) => "第 \{line} 行不是数字"
        err(too_big(_)) => "太大了"
        err(e) => "出错了：\{e}"
    }
}

fn first_word(s: String) -> String {
    const word = s.split(" ").first() else {
        return ""
    }
    match text.parse_int(word) {
        ok(n) => {
            log("开头是数字 \{n}")
            return "数字"
        }
        err(_) => {}
    }
    return word
}
```

- `e?` 出错就从函数返回；函数的错误类型里要包含它。几种错误用 `|` 并列，只能写在 `Result` 的第二个位置。
- `const x = 可能没有的值 else { ... }`：`else` 块最后必须是 `return`、`fail`、`break` 或 `continue`。`Result` 可以写 `else |e| { ... }`。
- 返回 `Result` 的函数里不能对 `Option` 用 `?`（X0352），用 `else` 换成自己的错误。`e ? "说明"` 能编译，但是说明不会显示，不要靠它给用户看原因。
- `match` 要处理所有情况。几种错误有同名的分支时写出类型：`err(net.NetErr.closed)`。分支里要做几件事就写成换行的大括号；**大括号的分支没有值**，要值就写成单个表达式，或者在里面 `return`。
- `Result` 不能丢着不管（X0353）：用 `?`、`match` 或 `else`。

## 5　线、接口、工具

线之间不直接互相调用，而是一方 `give` 一个接口，另一方 `need` 它，宿主按**键的名字**、接口和版本把它们接起来。测试时换一根假的线就行。

```x
use std.time

/// 记账本。
interface Ledger @1 {
    /// 现在的余额。
    fn balance() -> I64
    /// 记一笔，可以撤销。
    /// amount: 金额，可以是负数
    act record_entry(amount: I64)
}

/// 放在内存里的账本。
strand MemoryLedger @1 {
    /// 记账本。
    give ledger: Ledger@1
    keep total: I64 = 0

    weave {
        provide ledger = self
    }

    fn balance() -> I64 {
        return total
    }

    act record_entry(amount: I64) {
        forward {
            set total = total + amount
        }
        backward {
            set total = total - amount
        }
    }
}

/// 钱包。
strand Wallet @1 {
    need ledger: Ledger@1
    var last_used: Option[time.Instant] = none

    /// 存钱，返回新的余额。
    /// amount: 存多少
    tool deposit(amount: I64 in 1..=1_000_000) -> I64 {
        do ledger.record_entry(amount)
        set last_used = some(time.now())
        return ledger.balance()
    }
}
```

线的成员：

| 写法 | 含义 |
|---|---|
| `need 键: 接口@版本`，后面可加 `optional` | 依赖。可选的只能在 `during 键 { }` 里用 |
| `give 键: 接口@版本` | 提供。还要在 `weave` 里写 `provide 键 = self`，并实现接口的每个成员，签名逐字一致 |
| `keep 名字: 类型 = 初值` | 状态，换成新版本时保留 |
| `var 名字: 类型 = 初值` | 状态，每次激活重新开始 |
| `weave { }` | 启动时执行一次。里面不能有 `fire`、`pay` |
| `during 键 { }` | 这个依赖在的时候生效，离开时自动撤销 |
| `tool` | 给模型和用户调用。参数和结果会变成 JSON Schema，所以要写清文档，并尽量限制范围：`U8 in 1..=100`、`String len 1..=200` |
| `fn` | 内部函数，或者实现接口 |
| `act` | 可撤销的操作：`forward` 做，`backward` 撤 |

- **必须写 `///`** 的：`strand`、`interface`、`give`、`tool`、`membrane`、所有 `pub` 声明（X0901）。参数的说明写成 `/// 参数名: 说明`。
- **存进字段要写 `copy(...)`**（X0710）：把字符串、列表、表或含有它们的记录存进 `var`、`keep` 时用，例如 `set name = copy(input)`、`items.push(copy(item))`。数字、布尔、`none` 不用。
- **`need` 和 `give` 的键要同名**：`need ledger: Ledger@1` 只会接到 `give ledger: Ledger@1`。名字不同时编译没有错误，运行时说 `missing dependency …`，线不启动。
- 工具的参数和结果是 JSON：`Duration` 写 `"8s"`，`Bytes` 是 Base64，`Option` 可以省略，选择是 `"empty"` 或 `{"rect": {"w": 2.0, "h": 3.0}}`。不能有接口、`json.Value`、`Option[Option[T]]`（X0409）。
- 参数超出范围时，这一次调用被拒绝，线照常；字段、记录、返回值超出范围时整根线断线。
- 线不能加 `pub`，也不能把依赖当作值传来传去（X0453），只能写 `依赖.成员(...)`。
- 线里没有构造参数。要配置，就用工具来设置，或者写成常量。

## 6　效应：调用时要写明

有副作用的调用要在前面写关键字，签名里也要写 `uses`。编译器会检查，漏了就报错。

| 调用的是 | 写法 | 自己的签名 |
|---|---|---|
| `act`（可撤销） | `do canvas.add(name: "a")` | 不用写 |
| `uses fire`（撤不回：发请求、发邮件） | `fire mail.send(...)?` 换行 `compensate 补救动作`，没有补救就 `compensate none` | `uses fire` |
| `uses pay`（花钱：调模型） | `pay model.ask(q) within 2000tok, 8s` | `uses pay` |
| 两者都有 | `fire pay f(...) within 8s compensate none` | `uses pay, fire` |

```x
/// 邮件。
interface Mail @1 {
    /// 发一封，返回编号。
    fn send(to: String, body: String) -> Result[U64, MailErr] uses fire
    /// 撤回一封。
    fn recall(id: U64) uses fire
}

/// 发不出去的原因。
pub choice MailErr {
    refused
}

/// 通知。
strand Notify @1 {
    need mail: Mail@1

    /// 发通知，返回邮件编号。
    /// who: 收件人
    tool notify(who: String) -> Result[U64, MailErr] uses fire {
        const id = fire mail.send(to: who, body: "你好")?
            compensate none
        return ok(id)
    }
}
```

- **调用自己写的函数也一样**：函数签名写了 `uses fire`，每次调用它都要写 `fire f()` 换行 `compensate none`，在同一根线里也不例外。
- 要结果就写 `const id = fire ... compensate ...`。`fire` 是语句，不能写在别的表达式或 `match` 的单行分支里；唯一的例外是可以作 `together` 的一项，用来同时问几次大模型（`references/strands.md` 第 6 节）。
- `pay` 的结果多一种错误 `OverBudget`，所以类型是 `Result[T, E | OverBudget]`。单独处理就在 `match` 里写 `err(OverBudget) => ...`。
- `fire`、`pay` 不能写在 `weave`、`during`、`act`、lambda 里（X0442），只能写在工具和函数里。`draft`、lambda、`migrate`、字段的初值里连 `do` 也不能写；lambda 和 `migrate` 里还不能等待。
- `pay` 只能用在 `uses pay` 的函数上（X0421）。要给别的等待加时限，包一层：`fn ask_limited(q: String) -> String uses pay`，里面 `return slow.ask(q)`，再 `pay ask_limited(q) within 3s`。
- `act` 没写 `commutes` 时，同一时刻只能有一根线用它，否则启动报 X0821。要给几根线用，接口和实现都写 `commutes`，`backward` 只撤自己那一份。
- 还有 `do f(...) undo g(...)` 和 `fire ... after quiet`，见 `references/strands.md` 第 3、10 节。
- 调用依赖、`wait 5s`、`together` 会让出执行，等待期间别的调用可能改了字段。所以**等待之后重新读字段**，不要用等待之前存下的旧值去写（警告 X0460）。

## 7　X 里没有的东西

不要编造这些模块，编译不过，或者编译过了也不能运行：

- **命令行参数、标准输入**：只有 `x.pack` 里写了 `start` 的命令行程序读得到（`references/stdlib.md` 第 29 节）。**环境变量**用 `os.Environment`，要写 `--allow-env` 列出名字。别的程序，配置通过工具或 `keep` 传进来。
- **没有**正则、加密解密、数据库、压缩、线程和锁、异常、反射、自己写的宏。需要时用外部程序（`process.Program`）或网络服务。
- 不能打开任意路径、运行任意命令。一个依赖就是用户放行的一个文件夹、一个程序。

标准库里**接口存在，不等于能运行**。写应用时只用第一行的接口：

| | 接口 |
|---|---|
| `x run`、`xhost` 自带，放行就能用 | `net.Http`、`net.Live`、`net.Socket`、`fs.Folder`、`process.Program`、`system.Folder`、`system.Readers`、`system.Program`、`project.Project`、`os.Environment`、`os.Files`、`os.Directory`、`os.Changes`、`os.Sessions`；`system.Clock`、`system.Events`（不用放行）；命令行程序的 `cli.Terminal`、`system.Console`（`x.pack` 里写 `start`，Windows 上用 `x build 目录 --exe 文件` 做成独立程序，放行在编译时写定，见 `references/stdlib.md` 第 29 节）；网页由自己的线 `give` 一个 `net.Handler` |
| 只有专门的宿主才提供，直接运行报 `missing dependency` | `net` 的 `Resolver` `Listener` `Tcp` `Udp` `Server`；`window`、`gui`、`web`、`graphics`、`voice`、`media`、`devices`、`vault`、`ipc`、`admin`、`slots` 的全部接口；`jobs.Supervisor` |

- 随处能用的模块：`math`、`text`、`collections`、`time`、`date`、`random`、`encode`（base64、十六进制、网址的 `%`）、`hash`（SHA-256、HMAC）、`csv`、`io`（内存游标和有界缓冲）、`json`、`testing`、`upgrade`。第二行那些模块里的普通函数也能用，例如 `jobs` 算排期、`os` 拆路径。
- 做窗口：在 X IDE 里做成应用，或者写成网页（`net.Handler`）。不要用 `gui`、`window` 写一个运行不了的程序交给用户。
- `keep` 换成新版本时保留。**宿主重启以后还在不在，看启动时有没有写 `--state 目录`**：写了就存在那个目录里，没写就没了。IDE 做出来的软件总是存的。
- 没有定时任务的语法。要定时做事，写一个一直循环、`wait` 的常驻工具（见 `references/apps.md`）。

用户的要求碰到这些限制时，直接告诉用户做不到什么、可以怎么绕，不要写假的实现。

## 8　测试

文件名以 `_test.x` 结尾，和被测文件放在同一个目录。测试离线运行，时钟是虚拟的，`wait 1h` 立刻完成。

- `weave 线名` 织入一根线，得到句柄；`h.工具(...)` 调用工具，`h.键.成员(...)` 调用它提供的接口。
- 先织入假的提供方，再织入被测的线。假的提供方就是写在测试文件里的普通线。
- 句柄调用 `uses fire` 的工具照样写 `fire ... compensate none`，写成 `const r = fire h.工具(...)`，再 `expect`。
- 每个工具至少测一个成功、一个失败的情况。
- 文件夹、程序、HTTP、流式回答有现成的假线（`testing.FakeFolder` 等），WebSocket 要自己写（`references/network.md` 第 4 节）。

## 9　需要时再读

| 要做什么 | 读 |
|---|---|
| 查内置方法和标准库的函数 | `references/stdlib.md` |
| 联网、调用大模型、边收边显示、WebSocket、`resource` 局部连接、收发 JSON、对外提供网页 | `references/network.md` |
| 读写用户的文件、运行用户装好的程序 | `references/files.md` |
| 用假的提供方写测试、测 JSON 参数、测时间 | `references/testing.md` |
| `during`、`trial`、`hold`、`together`、草稿与许可、状态迁移、共享内存、`after quiet` | `references/strands.md` |
| 从头搭一个应用、常驻任务、让应用自己改自己、插件、拆成几个包、放在两台机器上 | `references/apps.md` |
| 看到一个诊断码不知道怎么改 | `references/diagnostics.md` |
