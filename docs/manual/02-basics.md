# 2　基础

本章的例子都是函数里的一段代码。

## 变量

```x 语句
const name = "小明"
var score = 60
set score = score + 10
log("\{name} 得了 \{score} 分")
```

- `const` 定下来就不变，`var` 可以变。能用 `const` 就用 `const`。
- 修改要写 `set`，这样一眼就能看出哪里改了东西。没有 `+=` 和 `++`。
- `log` 写一行日志。
- 类型一般不用写，编译器会推断。空的列表和表推断不出来，要写明：`var names: List[String] = []`。

**不许重名。** 新名字不能和已经看得见的名字相同，定义了又没用到也是错误。这两条能挡住很多粗心。

**命名：** 变量、函数用小写加下划线，例如 `total_price`；类型首字母大写，例如 `OrderItem`。名字只能用英文，中文写在文字和注释里。

## 数字

| 类型 | 用途 |
|---|---|
| `I64` | 整数，默认就是它 |
| `F64` | 小数，默认就是它 |
| `U8`、`U16`、`U32`、`U64`、`I8`、`I16`、`I32`、`F32` | 需要指定大小时用 |

```x 语句
const width = 12
const height = 5
const area = width * height
const cost = (area * 3) + 20
const half = 7 / 2
const rest = 7 % 2
const ratio = 7.0 / 2.0
log("\{area} \{cost} \{half} \{rest} \{ratio}")
```

- 两个整数相除，结果去掉小数部分：`7 / 2` 是 `3`。`%` 是余数。
- **加减和乘除混在一起时要写括号**：`(area * 3) + 20`。不用记先后顺序，也不会看错。
- 整数超出范围、除以零都会让程序停下，不会悄悄得到错的结果。
- 不同类型的数字不能直接一起算，要先转换：

```x 语句
const small: U8 = 200
const big: I64 = widen(small)
const back = narrow[U8](big + 100).unwrap_or(255)
const whole = round(3.6).unwrap_or(0)
log("\{big} \{back} \{whole}")
```

`widen` 换成更大的类型，一定装得下。`narrow` 换成可能装不下的类型，`unwrap_or(255)` 表示装不下时用 255。小数取整用 `round`（四舍五入）、`floor`、`ceil`、`trunc`。

`F64` 有很小的误差，`0.1 + 0.2` 不正好是 `0.3`。算钱用 `std.decimal`，它没有误差：

```x
use std.bigint
use std.decimal

/// 加上税，留两位小数。
fn with_tax(price: decimal.Decimal) -> String {
    const rate = decimal.make(units: bigint.of(108), digits: 2)
    return price.mul(rate).fixed(2)
}
```

整数超过 `I64` 的范围时用 `std.bigint`。

`widen` 只能往大处换：`U8` 到 `I64` 可以，`I64` 到 `F64` 不行，因为很大的整数会变得不准，这时用 `narrow[F64](x)`。

数字还可以这样写：

```x 语句
const million = 1_000_000
const mask = 0xff
const bits = 0b1010_0001
const tiny = 1.5e-3
log("\{million} \{mask} \{bits} \{tiny}")
```

整数还有几个方法。乘方写 `n.pow(3)`，绝对值写 `n.abs()`。溢出时不想让程序停下，就用 `checked_add`，它得到 `Option`：

```x 语句
const volume = 12.pow(3)
const gap = (3 - 10).abs()
const sum = volume.checked_add(gap).unwrap_or(0)
log("\{volume} \{gap} \{sum}")
```

### 按位计算

处理标志位、颜色、文件格式时用得到。平时可以跳过。

```x 语句
const color: U32 = 0x3366ff
const red = (color >> 16) & 0xff
const no_blue = color & ~0xff
const both = 0b0101 | 0b0010
log("\{red} \{no_blue} \{both}")
```

- `&` 与、`|` 或、`^` 异或、`~` 取反、`<<` 左移、`>>` 右移。几种混在一起要加括号。
- 只留低位用 `wrap_to[U8](x)`。算哈希时要让结果绕回，用 `a.wrapping_mul(b)`、`a.wrapping_add(b)`。

时长和 token 数有自己的写法和类型：`100ms`、`1.5s`、`30min`、`2h`、`2000tok`。同一种可以加减、比大小，不能和普通数字混用，所以不会把毫秒当成秒。

## 文字

```x 语句
const city = "杭州"
const line = "城市：\{city}，共 \{city.chars().len()} 个字"
const poem =
    \\床前明月光，
    \\疑是地上霜。
log("\{line}\n\{poem}")
```

- `\{...}` 把值放进文字里。大括号里不能再写带引号的文字，先存进一个 `const`。
- 不能用 `+` 拼接文字，用 `\{...}`。要在循环里一段段接长，写 `set text = "\{text}\{line}\n"`，接几万行也不慢。
- `\n` 是换行，`\t` 是制表符，`\"` 是引号，`\\` 是反斜杠，`\u{1F600}` 按编号写一个字符。
- 单引号里是一个字符：`'x'`，类型是 `Char`。`chars()` 得到的就是一个个 `Char`。
- 几行的文字，每行以 `\\` 开头，内容原样保留。
- `len()` 是**字节数**，一个汉字占 3 个字节。要字数，用 `chars().len()`。

什么值都能放进 `\{...}`，不用先转成文字：

| 值 | 显示成 |
|---|---|
| 小数 | `3.0`、`0.1`，整数值也带小数点 |
| 时长 | `1500ms`、`2s`、`90min`，用能整除的最大单位 |
| 列表、表 | `[1, 2]`、`["a", "b"]`、`{"a": 1}` |
| 记录、选择 | `Point { x: 1, y: 2 }`、`circle(2.0)` |
| 可能没有、可能失败 | `some(5)`、`none`、`ok(1)`、`err(not_found)` |
| 字节 | `0x00ff10` |

要固定几位小数，用 `text.fixed`，见[第 11 章](11-reference.md)。

常用的方法：`trim()` 去掉两头的空白，`split(",")` 切开，`contains("a")`、`starts_with("a")` 判断。更多在 [第 11 章](11-reference.md)。

## 判断

```x 语句
const age = 20
const member = true
if age >= 18 and member {
    log("可以进")
} else if age >= 18 {
    log("先办会员")
} else {
    log("不行")
}
const price = if member { 80 } else { 100 }
log("\{price} 元")
```

- 用 `and`、`or`、`not`，不用符号。`and` 和 `or` 混用要加括号。
- 语句开头的 `if` 用来做事，大括号里换行写语句。
- 用 `if` 选值时，必须写 `else`。每个分支只写一个表达式，可以换行。各分支的值要有相同的类型。

## 循环

```x 语句
var total = 0
for i in 1..=10 {
    if i % 2 == 0 {
        continue
    }
    set total = total + i
}
for fruit in ["苹果", "梨"] {
    log(fruit)
}
while total > 5 {
    set total = total - 5
}
log("\{total}")
```

- `1..=10` 包括 10，`0..10` 不包括 10。
- `break` 结束循环，`continue` 跳到下一次。
- `for` 只能走列表、映射、整数范围，和写了 `many` 的依赖（[第 10 章](10-upgrade.md)）。
- 循环里可以改正在走的那个列表，这一遍走的还是开始时的内容。

```x 语句
outer: for row in [[1, 0, 2], [3, -1]] {
    for i, value in row {
        if value < 0 {
            break outer
        }
        if value == 0 {
            continue outer
        }
        log("\{i}: \{value}")
    }
}
for i in (0..10).reversed() step 2 {
    log("\{i}")
}
```

第一段打印 `0: 1` 和 `0: 3`。每行序号从 0 开始，遇到 0 就换到下一行，遇到负数就结束两层循环。`while` 也能加标签。不需要的那一项可以写 `_`。

第二段打印 9、7、5、3、1。先倒过来，再隔两个数取一次。步长必须大于 0，和范围两头用同一种整数类型。

### 就地改表里的一项

```x 语句
var lists: Map[String, List[I64]] = Map.new()
const name = "a"
if not lists.contains(name) {
    set lists[name] = []
}
lists[name].push(3)
log("\{lists[name]}")

var counts: Map[String, I64] = Map.new()
counts.update(key: name, start: 0, f: |n| n + 1)
log("\{counts[name]}")
```

`set m[k] = v` 新增或替换一项。读 `m[k]` 时键必须存在，不确定就用 `m.get(k)`。`lists[name].push(3)` 直接修改已有的列表，嵌套赋值时只有最后一层的键可以是新的。`update` 把旧值交给函数，键不在时用 `start` 计算。

往映射里的列表加东西，直接写 `m[k].push(v)`。取出来、改好、再 `insert` 回去，每次都要复制整个列表，列表长了会很慢。

## 函数

能递归多深取决于每次调用占用的栈空间，每个线程默认有 16 MiB。遇到 `stack overflow` 时，可以在 `x run` 的 `--` 前加 `--stack 64m`，把每个线程的栈调到 64 MiB。

```x
/// 打折以后的价格。
/// price: 原价
/// percent: 打几折，80 就是八折
pub fn discount(price: I64, percent: I64) -> I64 {
    return (price * percent) / 100
}

fn total(prices: List[I64]) -> I64 {
    var sum = 0
    for p in prices {
        set sum = sum + discount(price: p, percent: 80)
    }
    return sum
}

fn double(n: I64) -> I64 {
    return n * 2
}

fn demo() -> I64 {
    return double(total([100, 50]))
}
```

- **参数有两个以上时，调用要写参数名**：`discount(price: p, percent: 80)`。这样不会把两个数写反。只有一个参数时可以不写。
- `pub` 表示别的模块也能用，必须写说明。
- 有返回值的函数，每条路都要 `return`。
- 参数不能修改。要改，先 `var x = 参数`。
- 没有默认参数，也没有同名的几个函数。
- 函数不能存进变量，也不能当参数传给自己写的函数。`|x| ...` 只能直接写在列表的方法里（[第 3 章](03-data.md)）。

## 注释

`//` 是给看代码的人的注释。`///` 是说明，写在声明上面，会出现在编辑器的提示和工具说明里。说明参数写成 `/// 参数名: 说明`。
