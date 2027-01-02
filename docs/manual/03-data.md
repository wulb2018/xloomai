# 3　数据

## 记录：把几个值放在一起

```x
/// 一本书。
pub record Book {
    /// 书名。
    title: String
    /// 价格，单位是分。
    price: I64
    /// 出版社，可能不知道。
    publisher: Option[String]
}

/// 打折。
/// percent: 80 就是八折
pub fn (var b: Book) discount(percent: I64) {
    set b.price = (b.price * percent) / 100
}

/// 显示成一行。
pub fn (b: Book) line() -> String {
    const yuan = b.price / 100
    return "《\{b.title}》\{yuan} 元"
}

fn demo() -> String {
    var b = Book { title: "活着", price: 4500, publisher: none }
    b.discount(80)
    return b.line()
}
```

- 创建记录时，没设默认值的字段要写全。可选字段的值不知道时写 `none`（见 [第 4 章](04-errors.md)）。
- `fn (b: Book) line()` 是给 `Book` 加的方法，用 `b.line()` 调用。会修改它的写 `(var b: Book)`。
- 把记录赋给另一个变量，得到的是独立的一份，改一个不影响另一个。

### 默认值、更新和拆开

```x
record Style {
    color: String = "black"
    width: F64 = 1.0
    name: String
}

fn label() -> String {
    const a = Style { name: "axis" }
    const b = Style { width: 2.0, ..a }
    const Style { color, width: w, .. } = b
    return "\{color} \{w}"
}
```

`a` 省略了颜色和宽度。`b` 只换了宽度，`a` 仍是原样。最后一行 `const` 把颜色取到 `color`，宽度取到 `w`，`..` 忽略剩下的字段。

- 默认值和顶层常量能写的式子一样，每次创建记录重新求值。字段类型用到类型参数时，只能默认成 `none`、`[]` 或 `Map.new()`。
- `..a` 写在最后，类型和类型参数都要相同。先求 `a`，再按声明次序算写出的字段，其他字段全部来自 `a`。
- 在函数体里用 `const` 拆开。可以嵌套记录，用 `_` 忽略某个字段。需要匹配特定的值时用 `match`。
- `json.decode` 和 `json.decode_strict` 在缺字段时才补默认值。写了 `null` 就按字段类型读。智能体调用工具时，参数里的记录仍要写全有默认值的字段。

### 不公开的字段和排序

```x
record Account {
    name: String
    private balance: I64 = 0
}

choice Level {
    low
    middle
    high
}

fn levels() -> List[Level] {
    return Level.all().reversed().sorted()
}
```

`private` 把读写限制在声明记录的模块内。别的模块要通过函数取得记录，不能直接构造或用 `..old` 更新。用 `Account { name, .. }` 仍能取公开字段。`private: Bool` 只是名叫 `private` 的字段。插值仍显示所有字段，所以这只能防止误改，不能保密。有不公开字段的记录不能用于 JSON、工具参数或结果、远程接口。

`Level.all()` 每次按声明顺序列出所有分支。只有不带类型参数、分支都不带数据的选择才有这个函数。自己声明了 `all` 分支时用自己的。

各部分都能排序时，记录按声明次序逐字段比较，选择先比分支次序再比内容。列表和字节串从头开始比，前缀相同时短的小。`false` 小于 `true`，`none` 小于 `some`。放在复合值里的 NaN 排最后，两个 NaN 排序时视作相同。大整数和十进制数请用 `a.compare(b) < 0`。

## 选择：几种情况里的一种

```x
/// 付款方式。
pub choice Payment {
    /// 现金。
    cash
    /// 银行卡。
    card(last4: String)
    /// 分期。
    installment(months: I64, monthly: I64)
}

fn describe(p: Payment) -> String {
    return match p {
        cash => "现金"
        card(last4) => "尾号 \{last4} 的卡"
        installment(months, monthly) => "分 \{months} 期，每期 \{monthly} 分"
    }
}

fn demo() -> String {
    const a = Payment.cash
    const b = Payment.installment(months: 3, monthly: 2000)
    return "\{describe(a)}；\{describe(b)}"
}
```

每种情况可以带自己的数据。创建时写 `Payment.cash`，在 `match` 里只写 `cash`。

## `match`：按情况处理

`match` 必须处理所有情况，漏了一种就是错误。以后给 `Payment` 加一种情况，编译器会指出每一处要跟着改的地方。

```x
fn size_name(n: I64) -> String {
    return match n {
        0 => "没有"
        1 => "一个"
        _ => "很多"
    }
}

fn report(n: Option[I64]) {
    match n {
        some(v) => {
            log("有值")
            log("是 \{v}")
        }
        none => {}
    }
}
```

- `_` 表示其余的情况。
- 可以匹配整数、文字、字符、`true`/`false`，也可以一层套一层：`some(ok(n))`、`err(not_found(id))`。
- 每种情况要做几件事时，用大括号。**大括号里不能得到值**，要得到值就写成一个表达式。

模式可以写得更细：一段数、几种并列、记录的字段、列表的各项，还可以加条件。

```x
record Order {
    total: I64
    paid: Bool
}

fn grade(score: I64) -> String {
    return match score {
        90..=100 => "优"
        60..90 => "及格"
        n if n < 0 or n > 100 => "不对：\{n}"
        _ => "不及格"
    }
}

fn status(o: Order) -> String {
    return match o {
        Order { paid: true, .. } => "已付款"
        Order { total: 0, .. } => "不用付"
        Order { total, .. } => "还差 \{total}"
    }
}

fn run(words: List[String]) -> String {
    return match words {
        [] | ["help"] => "用法"
        ["add", name] => "加上 \{name}"
        ["remove", ..names] => "去掉 \{names.len()} 个"
        [other, ..] => "不认识 \{other}"
    }
}
```

- `60..90` 不含 90，`90..=100` 含 100。字符也可以：`'a'..='z'`。
- `|` 表示几种里的任意一种。每一种绑定的名字要一样。
- `if` 后面是条件。条件不成立，就接着看下面的。
- 记录里写 `total`，就是把这个字段取出来用。没写全字段时，末尾写 `..`。
- 列表里 `..` 表示中间随便有几项，`..names` 把它们放进一个新列表。
- 从上往下找第一个合适的。有一行永远轮不到时，编译器会提醒。

## 包含自己的类型

把 `-(2 + 3)` 写成一棵树。加法有两个子表达式，取负只有一个，数字就是树的末端。

```x
choice Expr {
    num(value: F64)
    add(left: Expr, right: Expr)
    neg(inner: Expr)
}

fn eval(e: Expr) -> F64 {
    return match e {
        num(value) => value
        add(left, right) => eval(e: left) + eval(e: right)
        neg(inner) => -eval(e: inner)
    }
}

fn example() -> F64 {
    const sum = Expr.add(left: Expr.num(2.0), right: Expr.num(3.0))
    return eval(e: Expr.neg(sum))
}
```

`example()` 返回 `-5.0`。每次匹配都往下走一层，遇到 `num` 就有了答案。记录也能这样写，例如 `record Node { next: Option[Node] }` 用 `none` 表示末尾。两种类型可以互相包含。复制以后改其中一棵，另一棵保持原样。

如果写成 `record Node { next: Node }`，连最后一个节点都造不出来，编译器报 `X0326`。需要连续存很多项时，用 `List` 更快也更省空间。

深度按嵌套的层数计算。存盘最多 10,000 层，跨机器最多 100 层，工具参数的 JSON 通常能放约 60 到 90 层，取决于每层的写法。比较、转成文字时嵌套过深，可能用光栈而断线。

## 列表

```x 语句
var nums = [5, 3, 8]
nums.push(1)
const first = nums[0]
const maybe = nums.get(10)
const big = nums.filter(|n| n > 2)
const twice = big.map(|n| n * 2)
const sorted = twice.sorted()
log("\{first} \{maybe} \{sorted} 最大 \{sorted.last()}")
set nums[0] = 9
```

- `nums[0]` 取第一项，位置不存在时程序会停下。拿不准就用 `get`，得到 `Option`。
- `|n| n > 2` 是一个小函数，只能直接写在 `map`、`filter` 这些列表方法的括号里。

列表里放的是记录时，常用这些：

```x
/// 一笔账。
pub record Entry {
    /// 分类。
    kind: String
    /// 金额。
    amount: I64
}

fn report(entries: List[Entry]) -> String {
    const total = entries.map(|e| e.amount).sum()
    const top = entries.sorted_by(|e| -e.amount).take(3)
    const food = entries.find(|e| e.kind == "吃饭")
    const kinds = entries.group_by(|e| e.kind)
    return "共 \{total}，最大的三笔 \{top}，第一笔饭钱 \{food}，有 \{kinds.len()} 类"
}
```

- `sorted_by` 按你说的字段从小到大排。前面加负号，就是从大到小。
- `group_by` 得到一张表：每个分类对应一个列表。表的用法见下一节。
- `sorted_with(|a, b| ...)` 自己说谁排在前面，可以按几个条件排。
- `slice(start: 2, end: 5)` 取一段，`chunks(3)` 每三项一块，`unique()` 去掉重复的，`partition(|x| ...)` 分成符合的 `matched` 和其余的 `rest`。
- 用 `for i, x in xs {` 同时取序号和值。`for i, c in s.chars() {` 按字符编号，从 0 开始。
- `find` 找第一个符合的，`count` 数有几个，`min_by`、`max_by` 找最小、最大的一项。
- 全部方法见[速查表](11-reference.md)。它们都得到新的结果，原来的列表不变。
- 列表是一份内容，不是一个“指向”：`const old = xs` 以后再改 `xs`，`old` 不变。传给函数的也一样。

## 表：按名字查

```x 语句
var stock: Map[String, I64] = Map.new()
stock.insert(key: "苹果", value: 3)
stock.insert(key: "梨", value: 5)
const pears = stock.get("梨").unwrap_or(0)
for name in stock.keys() {
    log("\{name} 有 \{stock.get(name).unwrap_or(0)} 个")
}
log("\{pears}")
```

`stock["梨"]` 直接给出数量，键不在时会断线。`keys()` 的顺序就是放进去的顺序。

两个名字分别接收键和值。循环按插入顺序遍历开始时的表，途中增删改都不影响这一遍。`map_values` 把每个值换成新的。

```x 语句
var stock: Map[String, I64] = Map.new()
stock.insert(key: "苹果", value: 3)
for name, count in stock {
    log("\{name} 有 \{count} 个")
}
const doubled = stock.map_values(|n| n * 2)
log("\{doubled}")
```

## 不会弄混的编号

```x
/// 用户编号。
pub distinct UserId = U64

/// 订单编号。
pub distinct OrderId = U64

fn owner_line(user: UserId, order: OrderId) -> String {
    return "用户 \{user.value} 的订单 \{order.value}"
}

fn demo() -> String {
    return owner_line(user: UserId(7), order: OrderId(1001))
}
```

`distinct` 定义一个新类型，里面仍然是一个数，用 `.value` 取出来。把订单编号传给要用户编号的地方，编译器会报错。同一种之间可以加减和比大小。

## 限制范围和长度

```x
/// 一项订单。
pub record Line {
    title: String len 1..=50
    count: I64 in 1..=99
}

fn bigger(line: Line) -> Line {
    var next = line
    set next.count = next.count + 1
    return next
}
```

- 数写 `in`，例如 `I64 in 1..=99`（小的写在前面）；文字和列表写 `len`，例如 `String len 1..=50`（按字数）、`List[Line] len 1..=20`。
- 做这个记录、以后用 `set` 改它，都会检查。`count` 已经是 99 时调用 `bigger`，这根线当场断线，不会带着错的数继续算。
- 参数、返回值、`const`、`var`、`keep` 的类型上也可以写。
- 工具的参数不一样：超出范围时，只是这一次调用被拒绝，线照常运行。别的线调用你的接口时也这样。
- 外面来的数据可能超出范围，先自己判断再用，或者用 `json.decode`，它把超出范围当作普通的错误还给你。

## 适用于各种类型的函数

```x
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
    const n = largest([3, 9, 2])
    const s = largest(["b", "c", "a"])
    return "\{n} \{s}"
}
```

`T` 代表任何类型，`: Order` 要求它能比大小。要求只有四种：`Eq` 能判断相等，`Order` 能比大小，`Hash` 能作表的键，`Json` 能变成 JSON。
