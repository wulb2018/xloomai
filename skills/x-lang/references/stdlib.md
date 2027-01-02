# 内置方法和标准库

目录：1 预置的函数和类型 · 2 列表 · 3 表 · 4 字符串和字节 · 5 Option 和 Result · 6 数字转换 · 7 `std.math` · 8 `std.text` · 9 `std.collections` · 10 `std.time` · 11 `std.date` · 12 `std.json` · 13 `std.random` · 14 `std.encode`、`std.hash` · 15 `std.csv` · 16 常见任务的写法 · 17 `std.io` · 18 哪些接口能直接用 · 19 `std.system` · 20 `std.os` · 21 `std.jobs` · 22 `std.net` 的底层接口 · 23 界面：`std.window`、`std.gui`、`std.web`、`std.graphics` · 24 声音和媒体：`std.voice`、`std.media` · 25 设备、凭据和本机通信：`std.devices`、`std.vault`、`std.ipc` · 26 发布和维护：`std.release`、`std.slots`、`std.admin` · 27 调用 C 写的库：`x abi` · 28 `std.bigint`、`std.decimal` · 29 `std.args`、`std.cli`

`std.net` 见 `network.md`，`std.testing` 见 `testing.md`，`std.upgrade`、`std.project` 见 `apps.md`，`std.fs`、`std.process` 见 `files.md`。这里没列出的函数就是没有，不要猜名字。

调用规则：参数有两个以上时都要写名字，名字就是下面签名里的名字，例如 `xs.insert(index: 0, item: a)`。标 [改] 的方法会修改接收者，只能对 `var` 变量、线的 `var` / `keep` 字段调用。

## 1　预置的函数和类型

不用 `use`：

| 名字 | 说明 |
|---|---|
| `log(text: String)` | 写日志 |
| `fail(reason: String)` | 断线：这根线停下，做过的可撤销操作全部撤回。只用于程序缺陷，可以预料的失败用 `Result` |
| `copy[T](value: T) -> T` | 复制，存进线的字段时用 |
| `some(x)`、`none`、`ok(x)`、`err(e)` | 构造 `Option`、`Result` |
| `widen`、`narrow`、`round`、`floor`、`ceil`、`trunc` | 数字转换，见第 6 节 |

类型：`Bool`、`I8`–`I64`、`U8`–`U64`、`F32`、`F64`、`Char`、`String`、`Bytes`、`Unit`、`Duration`、`Tokens`、`List[T]`、`Map[K, V]`、`Option[T]`、`Result[T, E]`、`RangeErr`、`OverBudget`、`Preview[T]`。

## 2　列表 `List[T]`

| 方法 | 结果 |
|---|---|
| `len()`、`is_empty()` | `I64`、`Bool` |
| `get(index: I64)`、`first()`、`last()` | `Option[T]` |
| `contains(item: T)` | `Bool` |
| `map(f)` | `List[U]` |
| `filter(f)`、`any(f)`、`all(f)` | `List[T]`、`Bool`、`Bool` |
| `flat_map(f)`（`f` 得到列表） | `List[U]`，接成一个 |
| `find(f)`、`position(f)`、`count(f)` | `Option[T]`（第一个符合的）、`Option[I64]`（位置）、`I64` |
| `take(n: I64)`、`skip(n: I64)` | `List[T]`，超出范围不断线 |
| `slice(start: I64, end: I64)` | `List[T]`，第 `start` 到 `end`（不含）项，超出的部分忽略 |
| `filter_map(f)`（`f` 得到 `Option`） | `List[U]`，`none` 的去掉 |
| `partition(f)` | `collections.Partition[T]`：`.matched` 是符合的，`.rest` 是其余的 |
| `chunks(size)`、`windows(size)` | `List[List[T]]`：每 `size` 项一块；每相邻 `size` 项一个窗口 |
| `unique()` | `List[T]`，去掉重复的，留最先出现的 |
| `enumerate()` | `List[collections.Indexed[T]]`：`for p in xs.enumerate() {`，用 `p.index`、`p.value` |
| `reversed()`、`sorted()` | 新的列表；`sorted` 从小到大，元素要能比大小 |
| `sorted_by(\|x\| x.字段)` | 按字段从小到大，相等的保持先后。从大到小：`\|x\| -x.amount`，文字用 `.reversed()` |
| `sorted_with(\|a, b\| …)` | 条件成立时 `a` 排在 `b` 前面，用来按几个条件排 |
| `binary_search(item)` | `Option[I64]`，只用于从小到大排好的列表 |
| `min()`、`max()`、`min_by(f)`、`max_by(f)` | `Option[T]`，得到的是那一项，不是字段的值 |
| `sum()` | `T`，只能是数字、时长。合计字段：`xs.map(\|x\| x.amount).sum()` |
| `group_by(f)` | `Map[K, List[T]]`，键按第一次出现的先后；小数不能当键 |
| `fold(start: 0, f: \|acc, x\| …)` | 逐项合并，两个参数都要写名字 |
| `push(item: T)` [改] | 加到最后 |
| `pop()` [改] | `Option[T]`，去掉最后一项 |
| `insert(index: I64, item: T)` [改] | 插到第 `index` 项之前 |
| `remove(index: I64)` [改] | `Option[T]` |
| `extend(items: List[T])` [改] | 接上另一个列表 |
| `swap(a: I64, b: I64)` [改] | 交换两项 |
| `clear()` [改] | 清空 |

`xs[i]` 直接取，越界会断线；`set xs[i] = v` 直接改。**没有** `reduce`、`sort_by`、`join`、`index_of`、`for_each`：分别用 `fold`、`sorted_by`、`text.join`、`position`、`for`。

## 3　表 `Map[K, V]`

| 方法 | 结果 |
|---|---|
| `Map.new()` | 空表，类型要写在变量上 |
| `len()`、`is_empty()`、`contains(key: K)` | `I64`、`Bool`、`Bool` |
| `get(key: K)` | `Option[V]` |
| `keys()`、`values()` | `List[K]`、`List[V]`，按插入的顺序 |
| `entries()` | 遍历键和值：`for e in m.entries() {`，用 `e.key`、`e.value` |
| `map_values(f)` | `Map[K, U]`，键不变，值换成 `f` 的结果 |
| `m[k]`、`set m[k] = v` | 读不到就断线；写整项会新增。`m[k].push(x)` 就地改已有项 |
| `update(key: k, start: 0, f: \|n\| n + 1)` [改] | 有值时给旧值加一，没有时给 0 加一 |
| `insert(key: K, value: V)` [改] | 新增或换掉 |
| `remove(key: K)` [改] | `Option[V]` |
| `clear()` [改] | 清空 |

不能写 `m[key]`。没有表的字面量，要一项项 `insert`，或者 `collections.to_map([collections.pair(left: "a", right: 1)])`。

## 4　字符串 `String` 和字节 `Bytes`

| 方法 | 结果 |
|---|---|
| `len()` | `I64`，**字节数** |
| `is_empty()`、`contains(part: String)`、`starts_with(prefix: String)`、`ends_with(suffix: String)` | `Bool` |
| `split(sep: String)` | `List[String]` |
| `trim()`、`trim_start()`、`trim_end()`、`upper()`、`lower()` | `String` |
| `chars()`、`bytes()` | `List[Char]`、`Bytes` |

`Bytes` 不可变，方法有 `len()`、`is_empty()`、`get(i)` → `Option[U8]`、`b[i]` → `U8`（越界断线）、`slice(start:, end:)` → `Bytes`（超出范围的忽略）、`find(part: Bytes)` → `Option[I64]`、`list()` → `List[U8]`。`Bytes.of(items: List[U8])`、`Bytes.join(parts: List[Bytes])` 造新的。拼很长的：先 `push` 进 `List[U8]`，最后 `Bytes.of`。

字符串的替换、查找、截取在 `std.text` 里。字符串能用 `==`、`<` 比较，不能用下标取字符。

## 5　`Option[T]` 和 `Result[T, E]`

`Option`：`is_some()`、`is_none()`、`unwrap_or(default: T)`、`map(|v| …)`、`and_then(|v| …)`（得到 `Option`）、`ok_or(原因)`（变成 `Result`）。

`Result`：`is_ok()`、`is_err()`、`unwrap_or(default: T)`、`map(|v| …)`、`and_then(|v| …)`、`map_err(|e| …)`、`ok()`、`err()`（变成 `Option`）。

换错误类型再传出去：`load().map_err(|e| AppErr.config(e))?`。**没有** `unwrap`、`expect`：用 `?`、`match`、`else`。

## 6　数字转换

不同的数字类型不能直接一起算，也不会自动转换。

| 写法 | 用在 |
|---|---|
| `const b: I64 = widen(a)` | 换成更大的类型，一定装得下。目标类型写在变量上。`I64` 不能 `widen` 成 `F64` |
| `wrap_to[U8](x)` | 整数只留低位，不检查。只用在哈希、二进制格式里 |
| `narrow[U8](x)` | 换成任意数字类型，得到 `Result[U8, RangeErr]`。`I64` 换 `F64` 用 `narrow[F64](x)` |
| `round(x)`、`floor(x)`、`ceil(x)`、`trunc(x)` | 小数换成整数，得到 `Result[I64, RangeErr]`。`round` 四舍五入，正好一半时远离 0。要保留几位小数，用 `text.fixed`（得到文字）或 `math.round_to`（得到小数） |

```x
fn average(xs: List[I64]) -> F64 {
    var total = 0
    for x in xs {
        set total = total + x
    }
    if xs.is_empty() {
        return 0.0
    }
    const sum = narrow[F64](total).unwrap_or(0.0)
    const n = narrow[F64](xs.len()).unwrap_or(1.0)
    return sum / n
}
```

整数的方法：`pow(power: I64)`、`abs()`（有符号的才有）；溢出时得到 `none` 的 `checked_add`、`checked_sub`、`checked_mul`；溢出时绕回的 `wrapping_add`、`wrapping_sub`、`wrapping_mul`；`count_ones`、`leading_zeros`、`trailing_zeros`；`rotate_left(bits)`、`rotate_right(bits)`。`+` `-` `*` 溢出会断线，移位的位数超出位宽也会断线。

```x
fn checksum(data: List[U8]) -> U32 {
    var h: U32 = 2166136261
    for b in data {
        set h = (h ^ widen(b)).wrapping_mul(16777619)
    }
    return h
}
```

## 7　`std.math`

常量 `pi`、`e`。都是 `F64`：`sqrt(x)`、`pow(base, power)`、`exp(x)`、`ln(x)`、`log10(x)`、`sin(x)`、`cos(x)`、`tan(x)`、`atan2(y, x)`、`abs(x)`。任何能比大小的类型：`min(a, b)`、`max(a, b)`、`clamp(x, lo, hi)`。`is_nan(x)`、`is_infinite(x)`；`to_bits(x)`、`from_bits(bits)` 和 `U64` 互换。整数的上下限是常量：`min_i8`、`max_i8`、`max_u8`、`min_i16`、`max_i16`、`max_u16`、`min_i32`、`max_i32`、`max_u32`、`min_i64`、`max_i64`、`max_u64`。整数用自己的方法（第 6 节）。

按位数取整，结果还是小数：`round_to(x, digits)` 四舍五入，`floor_to`、`ceil_to`、`trunc_to` 往小取、往大取、去掉后面的部分。`math.round_to(x: 1.005, digits: 2)` 是 `1.01`；`digits` 是 0 就是取整，-2 是整百。

## 8　`std.text`

| 函数 | 结果 |
|---|---|
| `join(parts: List[String], sep: String)` | `String` |
| `repeat(s: String, times: I64)` | `String` |
| `replace(s: String, old: String, new: String)` | `String`，全部替换 |
| `find(s: String, part: String)` | `Option[I64]`，字节位置 |
| `rfind(s: String, part: String)` | `Option[I64]`，最后一次出现的字节位置 |
| `split_once(s: String, sep: String)` | `Option`，里面有 `.left`、`.right` |
| `strip_prefix(s: String, prefix: String)`、`strip_suffix(s: String, suffix: String)` | `Option[String]` |
| `lines(s: String)`、`words(s: String)` | `List[String]`；`words` 按空白切，不留空的 |
| `wrap_lines(s: String, width: I64)` | `List[String]`，按词折行 |
| `title(s: String)`、`reverse(s: String)` | `String` |
| `is_letter(c: Char)`、`is_digit`、`is_space`、`is_upper`、`is_lower` | `Bool`，按 Unicode 的类别。`is_digit` 也认别国文字的数字；只要 `0` 到 `9` 就写 `c >= '0' and c <= '9'` |
| `graphemes(s: String)` | `List[String]`，按看得见的一个字切开，表情和带附加符号的字母不拆散 |
| `nfc(s: String)`、`nfd`、`nfkc`、`nfkd` | `String`，Unicode 规范化。比较、存用户输入的文字以前用 `nfc`，搜索用 `nfkc` |
| `slice(s: String, start: I64, end: I64)` | `String`，按**字符**数，不含 `end`，超出的部分忽略 |
| `from_chars(chars: List[Char])` | `String` |
| `code(c: Char)`、`from_code(n: U32)` | `U32`、`Option[Char]` |
| `parse_int(s: String)`、`parse_float(s: String)` | `Result[I64, NumErr]`、`Result[F64, NumErr]`，前后不能有空格，先 `trim()` |
| `to_base(n: I64, base: I64)`、`hex(n: I64)`、`parse_base(s: String, base: I64)` | `String`、`String`、`Result[I64, NumErr]`；2 到 36 进制，不带 `0x` |
| `decode(b: Bytes)`、`decode_lossy(b: Bytes)` | `Option[String]`、`String` |
| `fixed(x: F64, digits: I64)` | `String`，固定位数的小数，四舍五入：`12.5` 两位是 `"12.50"` |
| `thousands(s: String)` | `String`，加千分位的逗号：`thousands("\{n}")`、`thousands(text.fixed(x: price, digits: 2))` |
| `pad_left(s: String, width: I64, fill: Char)`、`pad_right` | `String`，补到 `width` 个字符：`pad_left(s: "7", width: 2, fill: '0')` 是 `"07"` |

`NumErr` 的分支：`empty`、`invalid`、`out_of_range`。

## 9　`std.collections`

`use std.collections as coll`：`coll.pair(left: a, right: b)` 得到 `Pair[A, B]`，有 `left`、`right` 两个字段；`coll.range(start: 0, end: n)`；`coll.sum(xs)`（`List[I64]`）；`coll.zip(left: a, right: b)`；`coll.concat(a: xs, b: ys)`；`coll.to_map(pairs)` 把 `List[Pair[K, V]]` 做成映射。

## 10　`std.time`

| 函数 | 结果 |
|---|---|
| `now()` | `Instant`，字段 `unix_ns: I64`（UTC） |
| `since(t: Instant)` | `Duration` |
| `unix_ms(t: Instant)` | `I64` |
| `monotonic()` | `Duration`，只用来量间隔 |
| `from_ns(ns: I64)`、`to_ns(d: Duration)` | `Duration`、`I64` |

几月几日几点用 `std.date`。`Duration` 之间能加减和比较，不能乘除：要乘，先 `to_ns` 再 `from_ns`。

## 11　`std.date`

日期、星期、时区。`time.Instant` 是时刻，`date.DateTime` 是某个时区的年月日时分秒，字段是 `year`、`month`、`day`、`hour`、`minute`、`second`、`ns`。写了 `use std.date` 就不能再有叫 `date` 的变量，常写成 `use std.date as cal`。

时区 `Zone`：`date.Zone.local` 是这台电脑的（测试里固定是 UTC），`date.Zone.utc`，`date.Zone.fixed(minutes: 480)` 是北京时间。

| 函数 | 结果 |
|---|---|
| `now(zone: Zone)`、`from_instant(t: time.Instant, zone: Zone)` | `DateTime` |
| `of(year: I64, month: I64, day: I64)` | `Option[DateTime]`，没有这一天时是 `none` |
| `parse(s: String)` | `Result[DateTime, DateErr]`，读 `2026-12-23`、`2026-12-23 09:05`，前后不能有空格 |
| `parse_as(s: String, pattern: String)` | 同上，按格式读：`parse_as(s: "2026/1/5", pattern: "YYYY/M/D")` |
| `parse_instant(s: String, zone: Zone)` | `Result[time.Instant, DateErr]`，读接口常用的 `2026-12-23T01:05:00Z`；没有写时区的按 `zone` 算 |
| `iso(t: time.Instant, zone: Zone)` | `String`，`2026-12-23T09:05:00+08:00` |
| `days_in_month(year: I64, month: I64)` | `I64` |

`DateTime` 的方法：`format(pattern)`、`weekday()`（1 是星期一，7 是星期日）、`add_days(days)`、`add_months(months)`、`add(by: Duration)`（往前写 `0s - 1h`）、`days_until(other)`、`is_before(other)`、`at(hour, minute, second)`（同一天的另一个时刻，`Option`）、`to_instant(zone)`（`Option[time.Instant]`）。`DateTime` 不能用 `<` 比，能用 `==`。

格式：`YYYY` `YY` `MM` `M` `DD` `D` `HH` `H` `mm` `m` `ss` `s` `SSS`（毫秒），大小写不能错：月是大写的 `MM`，分是小写的 `mm`，没有 `yyyy`、`dd`、`hh`。别的英文字母放在方括号里：`"[at] HH:mm"`；汉字和标点直接写。写错了会断线，所以格式写成固定的文字，不要用用户输入的。

`DateErr` 的分支：`syntax(column, reason)`、`not_real`（没有这一天，例如 2 月 30 日）、`out_of_range`。

## 12　`std.json`

直接解码成自己的类型，范围和长度限制一起检查。能用 `decode` 就不要手工解析。

| 函数 | 结果 |
|---|---|
| `decode[T](text: String)` | `Result[T, JsonErr]`，多余的字段忽略 |
| `decode_strict[T](text: String)` | 同上，多余的字段报错 |
| `encode(value: T)`、`pretty(value: T)` | `String` |
| `parse(text: String)` | `Result[Value, JsonErr]`，任意的 JSON |
| `get[T](value: Value, path: String)` | `Result[T, JsonErr]`，按路径取一处，例如 `"$.items[0].name"` |
| `to_value(value: T)`、`from_value[T](value: Value)` | `Value`、`Result[T, JsonErr]`，自己的类型和任意的 JSON 互换 |

JSON 里可能没有的字段，类型写成 `Option[T]`。`JsonErr` 的分支：`syntax(line, column, reason)`、`missing(path)`、`unknown(path)`、`duplicate(path)`、`wrong_type(path, want, got)`、`out_of_range(path, want)`；直接 `"\{e}"` 就能显示。

选择的编码：不带数据的分支是字符串 `"empty"`，带数据的是 `{"circle": {"radius": 2.0}}`。别人的格式对不上时，用 `parse` 加 `get`。字段名和 X 的命名规则（小写加下划线）对不上时也一样，`get` 的路径可以写任何名字，例如 `"$.maxTokens"`。

```x
use std.json

record User {
    name: String len 1..=50
    age: Option[U8]
    tags: List[String]
}

fn load(input: String) -> Result[User, json.JsonErr] {
    return json.decode[User](input)
}

fn save(user: User) -> String {
    return json.encode(user)
}

fn first_reply(input: String) -> Result[String, json.JsonErr] {
    const v = json.parse(input)?
    return json.get[String](value: v, path: "$.choices[0].message.content")
}
```

## 13　`std.random`

生成器是一个值，要用 `var`。同一个种子得到同一串数。

| 函数、方法 | 结果 |
|---|---|
| `seeded(seed: I64)` | `Random` |
| `system_seed()` | `I64`，每次不同；测试里总是 1 |
| `r.int(lo: I64, hi: I64)` [改] | `I64`，**两头都算**；`lo` 大于 `hi` 时断线 |
| `r.float()` [改] | `F64`，0 到 1，不会是 1 |
| `r.pick(xs)` [改] | `Option[T]`，随机取一项 |
| `r.shuffle(xs)` [改] | `List[T]`，打乱以后的新列表 |

```x
use std.random

/// 猜数字。
strand Guess @1 {
    keep dice: random.Random = random.seeded(random.system_seed())
    keep secret: I64 = 50

    /// 换一个数，1 到 100。
    tool restart() -> Unit {
        set secret = dice.int(lo: 1, hi: 100)
    }

    /// 猜一次。
    /// n: 猜的数
    tool guess(n: I64) -> String {
        if n == secret {
            return "对了"
        }
        if n < secret {
            return "小了"
        }
        return "大了"
    }
}
```

不能用来做密码、令牌、密钥。

## 14　`std.encode`、`std.hash`

文字换成字节用 `s.bytes()`，换回来用 `text.decode(b)`。解码不认得时是 `none`。

| 函数 | 结果 |
|---|---|
| `encode.base64(b: Bytes)`、`encode.base64_url(b: Bytes)` | `String`，标准的、网址用的（不补 `=`） |
| `encode.from_base64(s: String)` | `Option[Bytes]`，两种都认 |
| `encode.hex(b: Bytes)`、`encode.from_hex(s: String)` | `String`、`Option[Bytes]` |
| `encode.percent(s: String)`、`encode.from_percent(s: String)` | `String`、`Option[String]`，网址里的 `%` 写法。只用在一个参数或一段路径上，不用在整个网址上 |
| `hash.sha256(b: Bytes)` | `Bytes`，32 个字节 |
| `hash.hmac_sha256(key: Bytes, message: Bytes)` | `Bytes`，签名用 |

```x
use std.encode
use std.hash

/// 搜索的网址。
fn search_url(words: String) -> String {
    return "https://example.com/search?q=\{encode.percent(words)}"
}

/// 内容的摘要，例如用来判断文件变了没有。
fn digest(body: String) -> String {
    return encode.hex(hash.sha256(body.bytes()))
}
```

## 15　`std.csv`

| 函数 | 结果 |
|---|---|
| `parse_table(s: String)` | `Result[List[Map[String, String]], CsvErr]`，第一行是表头，每行按列名取 |
| `parse(s: String)` | `Result[List[List[String]], CsvErr]`，没有表头 |
| `write_table(columns: List[String], rows: List[Map[String, String]])`、`write(rows: List[List[String]])` | `String`，需要时自动加引号 |

`CsvErr` 的分支：`syntax(line, reason)`、`columns(line, want, got)`（格数和表头不一样）、`same_name(name)`。给 Excel 打开的文件，开头加 BOM，否则汉字是乱码：`"\u{FEFF}\{csv.write(rows)}"`。

```x
use std.csv
use std.text

/// 某一列的合计，不是数的格不算。
fn total(file: String, column: String) -> Result[F64, csv.CsvErr] {
    var sum = 0.0
    for row in csv.parse_table(file)? {
        set sum = sum + text.parse_float(row.get(column).unwrap_or("")).unwrap_or(0.0)
    }
    return ok(sum)
}
```

## 16　常见任务的写法

```x
use std.date
use std.text
use std.time

const clock: String = "M月D日 HH:mm"

record Score {
    name: String
    points: I64
}

/// 按分数从高到低排，分数相同的保持原来的先后。
fn by_points(scores: List[Score]) -> List[Score] {
    var out: List[Score] = []
    for s in scores {
        var at = out.len()
        while at > 0 and out[at - 1].points < s.points {
            set at = at - 1
        }
        out.insert(index: at, item: s)
    }
    return out
}

/// 每个词出现几次。
fn count_words(input: String) -> Map[String, I64] {
    var counts: Map[String, I64] = Map.new()
    for word in input.split(" ") {
        if word.is_empty() {
            continue
        }
        counts.update(key: word, start: 0, f: |n| n + 1)
    }
    return counts
}

/// 第一个符合的位置。
fn index_of(xs: List[String], want: String) -> Option[I64] {
    for i in 0..xs.len() {
        if xs[i] == want {
            return some(i)
        }
    }
    return none
}

/// 最多留 n 个字，多出来的用省略号代替。
fn shorten(s: String, n: I64) -> String {
    if s.chars().len() <= n {
        return s
    }
    const head = text.slice(s: s, start: 0, end: n)
    return "\{head}…"
}

/// 给用户看的时间，例如“12月23日 09:05 星期三”。
fn shown(at: time.Instant) -> String {
    const d = date.from_instant(t: at, zone: date.Zone.local)
    const names = ["一", "二", "三", "四", "五", "六", "日"]
    return "\{d.format(clock)} 星期\{names[d.weekday() - 1]}"
}

/// 金额，例如“¥1,234.50”。
fn money(x: F64) -> String {
    return "¥\{text.thousands(text.fixed(x: x, digits: 2))}"
}

/// 离下一次几点整还有多久，按这台电脑的时区。
fn until_hour(hour: I64) -> Option[Duration] {
    const here = date.now(date.Zone.local)
    var next = here.at(hour: hour, minute: 0, second: 0)?
    if not here.is_before(next) {
        set next = next.add_days(1)
    }
    const at = next.to_instant(date.Zone.local)?
    return some(time.from_ns(at.unix_ns - time.now().unix_ns))
}
```

## 17　`std.io`

`cursor(data: Bytes)` 返回 `Cursor`。用 `var` 保存。`position` 是下一次读的字节位置，初始为 0。`read(n)` 最多取 n 字节，末尾返回空字节。`read_exact(n)` 少于 n 字节时返回 `IoErr.unexpected_eof(needed, available)`。负长度报 `invalid_length`。`seek` 使用 `SeekFrom.start(n)`、`current(delta)` 或 `end(delta)`，返回新位置，允许超过末尾，结果为负或溢出报 `invalid_position`。所有失败都不移动游标。处理文件先用获得许可的 `fs.Folder` 读取数据。

```x
use std.io

fn header(data: Bytes) -> Result[Bytes, io.IoErr] {
    var input = io.cursor(data)
    return input.read_exact(8)
}
```

分块收发用 `buffer(capacity: I64) -> Result[Buffer, BufferErr]`，容量必须为正，按字节计。`size` 只计未读数据。`write(data)` 返回写入量，`write_all(data)` 空间不足不会写入。`finish()` 表示没有后续输入，仍可读剩余内容。`read(n)` 返回 `Result[Option[Bytes], BufferErr]`。`read_exact(n)` 直接返回 `Result[Bytes, BufferErr]`。`read_until(delimiter)` 包含末尾的分隔字节，`read_line()` 按 UTF-8 解码并去掉 LF 或 CRLF。不要把每个分块单独解码。

`would_block` 表示暂时不能完成，先等新输入或读走已有数据，不能在原地空转。`too_large` 表示请求超过容量，或分隔符还没到缓冲就满了。确认输入结束后调用 `finish` 取得无换行尾段。读取失败不消耗数据。`invalid_utf8` 后可用 `read_until(10)` 取回原始行。普通读取的 `none` 表示输入结束且已读空，空行是 `some("")`。不要手工改动字段或把整个缓冲区发送给外部。

```x
use std.io

fn read_tag(data: Bytes) -> Result[Option[Bytes], io.BufferErr] {
    var input = io.buffer(1024)?
    input.write_all(data)?
    input.finish()
    return input.read_until(0)
}
```

`std.io.Buffer.read_vectored(lengths)` 每段返回至多指定字节数，`write_vectored(parts)` 返回实际写入的总量。`copy_from(source: c, limit: 4096)` 返回已推进的新游标。只把返回值用于下次复制，避免重复字节。精确读用 `read_exact`，需要全写用 `write_all`。

## 18　哪些接口能直接用

第 19 节以后的模块里有很多接口。**接口在标准库里，不等于能运行**：

| 能用吗 | 接口 |
|---|---|
| `x run`、`xhost` 自带，放行就能用 | `system.Folder`、`system.Readers`（`--allow-read`、`--allow-write`）、`system.Program`（`--allow-program`），`os.Files`、`os.Directory`（`--allow-read`、`--allow-write`），`os.Changes`（`--allow-read`），`os.Sessions`（`--allow-program`），`os.Environment`（`--allow-env 线.键=名字,名字`），`system.Clock`、`system.Events`（不用放行），`cli.Terminal`、`system.Console`（只给 `x.pack` 写了 `start` 的程序），以及 `net.Http`、`net.Live`、`net.Socket`、`fs.Folder`、`process.Program`、`project.Project` |
| 没有自带，直接运行报 `missing dependency` | 其余的全部，例如 `net.Tcp`、`window.Desktop`、`gui.Native`、`voice.Audio` |

- 做不到、会得到 `permission_denied` 的：`os.Directory` 彻底删除、建链接、改权限；给 `os.Sessions` 的程序设环境变量；`os.Environment` 的 `directory`、`version`。`system.Clock.zone` 总是 `not_found`。
- 用户没有说明他的宿主提供这些接口时，不要用第二行的接口写应用。告诉用户做不到，或者换成网页、外部程序、X IDE 里的应用。
- 这些模块里的普通函数和方法不用提供方，随处能用。
- 用 `resource` 声明的接口（`Readers`、`Files`、`Sessions`、`Tcp` 等），打开时写 `resource 名字 = 键.open(...)?`，编号只能交回同一个键，最后 `close`。

## 19　`std.system`

宿主支持时，用 `need files: system.Folder@1` 直接接收结构化文件错误，见 [files.md](files.md)。它与 `fs.Folder@1` 是两个接口，成功值相同。

用 `need app: system.Program@1` 区分 `ProcessOutput.status` 和 `ProcessFailure`。前者是 `ExitStatus`，后者包含 `cause: SystemErr`、`phase: ProcessPhase`、`state: ProcessState`。传入 `process.Call`，仍用 `fire` 和补偿。详见 [files.md 第 5.1 节](files.md)。

`Progress.remaining_bytes()` 只按已知有效进度计算差额。`SystemErr.wait_for_ready()` 只提示等待条件变化。`ProcessFailure.confirmed_not_started()` 同时核对阶段、状态及原因。不要自动重放写入或启动。

统一返回 `system.SystemErr` 时可调用 `from_fs(operation: String, error: fs.FsErr)`、`from_process(error: process.ProcessErr)`、`from_cursor(operation: String, error: io.IoErr)` 或 `from_buffer(operation: String, error: io.BufferErr)`。这些纯函数不发起操作。传固定操作名，不传路径、输入或诊断文字。

```x
use std.fs
use std.system

fn read_error(problem: fs.FsErr) -> system.SystemErr {
    return system.from_fs(operation: "fs.read", error: problem)
}
```

- 按 `kind: ErrorKind` 分支。未知的稳定类别用 `other(name: String)`。`origin: Origin` 区分 `os`、`policy`、`library`、`reconstructed` 和 `unknown`。旧文件和程序错误的来源未知，转换不带出路径或原因文本。
- `raw: RawCode` 用 `present(domain: String, code: I64)`、`absent` 或 `not_recorded`。本地内存错误确实无码，旧文件和程序错误未记录码。不要从类别猜测系统码。
- `progress: Progress` 有 `bytes(requested: Option[I64], completed: Option[I64])`、`unknown` 和 `not_applicable`。内存精确读失败时 `unexpected_eof` 的 `available` 是可读量，`completed` 为 `some(0)`。`outcome_known` 表示实际效果是否确定。
- `retry: Retry` 为 `no`、`when_ready` 或 `unknown`。仅内存缓冲的 `would_block` 建议等条件变化。未经确认不要重放有副作用的操作。转换不获取权限。

### 有界消息和等待（`WaitEnd`）

用 `system.Events@1` 的 channel、group 创建 `ChannelId`、`GroupId`。send 入队，select(owner, sources, deadline) 登记一次等待，返回 `WaitId`。截止用 now_ms 同域的绝对毫秒。`take` 返回 `Result[Option[WaitEnd], SystemErr]`。`ok(none)` 仍待决，`ok(some(end))` 只交付一次。`WaitEnd` 可为 message、drained、expired、cancelled 或 failed。cancel 单个或 stop 整组后仍要领取已决结果，再 finish。close 后读完才能 release。上限见 spec/std.md 18.5。测试文件里 weave testing.FakeEvents，p.advance(delta) 推动时钟，p.fail(id, cause) 注入故障。当前没有自动绑定的系统事件源。

### 终端与时间

`std.system.Console@1` 的 `info` 区分 `Standard` 三路的 `Endpoint`，`TerminalSize` 用字符格数。输入的 `InputMode.hidden` 只对终端生效，不能回退到普通回显。`read`、`write`、`flush` 需要 fire。`Clock@1` 的 `tick` 与 `sleep_until` 配合 `std.time.deadline` 和 `Deadline.remaining`，不把墙钟时间用于超时。

`Clock.zone` 返回带版本的 `std.date.ZoneTable`。每条 `Transition` 给出变更时刻与新偏移。用 `offset_at` 查询偏移，用 `resolve` 将本地日历值转成 `Resolution`。明确处理 skipped、unique、repeated 和 `ZoneErr`，不可把范围不足当作跳时。

## 20　`std.os`

`OsString` 保留 linux(Bytes) 或 windows(List[U16])，`wide` 从文本生成后者。strict 严格转文本，display 只展示，has_zero 检查嵌零。path 返回 `Path`（含 `Prefix`、原始前缀、根、绝对标志和分量）。strip_prefix 和 relative_to 返回可选的原始分量列表，不推导授权。`parent`、`file_name`、`file_stem`、`extension`、`join` 返回可选的原始字符串，区分没有结果与空值。`os.join_paths(items: paths, windows: win)` 需要目标平台，失败时 `PathListError` 指出第一项错误的下标。`split_paths` 按原值平台拆出各项，保留空项。`Environment` 的 snapshot 返回含 `Variable` 的 `Snapshot`，另有 directory、version。须单独提供并放行。

```x
use std.os

/// Windows 路径里不带扩展名的文件名。
fn title(path: String) -> String {
    const raw = os.wide(path)
    return raw.file_stem().unwrap_or(raw).display()
}
```

### 原始文件名与按对象保存

`std.os.Relative` 保存各层 `OsString`。它和 `OpenOptions` 的 `valid(windows)` 只做预检。`Files@1` 的 `open` 需要 fire，按 `FileTarget`、`Access`、`Creation` 和 sparse 打开 `FileId`。用 `resource` 限制借用。`FileLock` 控制整文件锁，`Sync` 区分数据和元数据。临时文件完整写入后才用 `Replacement` 发布。`Publication` 和 `PublishFailure` 分别记录可见性与同步证据，报错时不能直接假设文件未变。

`Directory@1` 单独放行，枚举返回 `DirectoryEntry`、`Metadata`、`NodeKind` 和可选 `FileIdentity`。`Permissions` 区分 Unix 模式与 Windows DACL。回收与永久删除各自授权。旧 Folder 不跟随链接。本组接口依赖宿主支持。

### 观察目录与比较快照

`std.os.Changes@1` 用 `WatchId` 取得一次观察期内的 `Listing` 和 `Hint`。把序号和单调时间交给 `Pending.decide`，依照 `Decision` 等待、重扫、报告冲突或停止。列表不完整时不能推断删除。`Listing.compare` 以原始名字生成 `Delta`，同名异对象单列冲突。`ScanError` 区分根变化、缺项、旧序号和无效数据。离线运行 `x run spec/examples/changes.x compare --json` 时传一个含 baseline 和 current 的 JSON 对象。

### 进程会话

`std.os.Sessions@1` 通过 `open(Spawn)` 启动已授权的固定程序。`SessionId` 只在所有者调用内借用，`ChildInfo` 的 pid 只供观察。`Transport` 选管道或伪终端，`Containment` 指定管理范围。需要整树保证时用 strict_tree，不支持就拒绝启动。

写入检查实际量，`close_input` 只关闭输入。按 `Channel` 区分 stdout、stderr 和合并的 terminal，`PipeRead` 分开数据、超时和 EOF。`join` 返回 none 只代表这次没有取得终态。`Completion` 保留实际退出状态、`StopReason` 和截断证据。`send_signal` 使用 `Signal` 和 `Recipient`，不接收任意 PID。`stop` 请求停止，`close` 释放会话。使用前需要宿主绑定。

## 21　`std.jobs`

算排期不需要提供方。`due` 的 `through` 是做完的最后一个槽号，从来没做过写 `-1`；`slots` 是这次要做的，全部做完才保存 `Batch.through`。参数不合理时是 `none`。

```x
use std.jobs

/// 每分钟一次，电脑睡过去以后只补最近的一次。
fn next_run(now_ms: I64, done: I64) -> Option[jobs.Batch] {
    const every_minute = jobs.Schedule {
        origin_ms: 0,
        interval_ms: 60_000,
        policy: jobs.Missed.latest,
    }
    return every_minute.due(now_ms: now_ms, through: done)
}
```

`Supervisor@1` 按 `Intent` 和 `Lifetime` 申请 `Claim`，用 `Lease` 核对身份。`Admission` 判断当前单实例登记能否复用。`Progress` 保存序号和 `Phase`，仅接受连续 `Update`。`Recovery` 分开首次启动、重连、核实、交付和已完成。`Budget` 只限制重连，不负责重启。

`Schedule` 按 `Missed` 生成 `Batch`，latest 取最新，skip 跳过错过的槽，bounded 按顺序补跑。持久水位不可回退，操作号跨重试保持稳定。计划计算不注册系统服务。

## 22　`std.net` 的底层接口

一般的应用用 `Http`、`Live`、`Socket`、`Handler`（`network.md`），不需要这一节。

`std.net.Resolver@1` 解析 `Endpoint`，`Family` 指定地址族。`Listener@1` 用 `ListenerId` 等待一次性 `AcceptTicket`，`Tcp@1` 用 `TcpOpen` 和 `Route` 主动连接或取走连接。`TcpId` 上的 `StreamRead` 区分非空数据、超时和结束，`Half` 指定半关闭方向。`Udp@1` 使用 `UdpId`、`Membership` 和 `Datagram`，完整性见 `Integrity`。`Server@1` 用 `ExchangeId` 处理一次入站 HTTP 流式响应或 WebSocket 升级。

这些依赖仍需 x.pack 的 `allow net`。发起线的地址范围不包含密钥，不能代替宿主对监听、代理、解析结果、组播和实际目标的逐项放行。新提供方接入前只做编译和离线替身验证。

## 23　界面：`std.window`、`std.gui`、`std.web`、`std.graphics`

**`std.window`**　`begin` 从 `WindowId` 和 `Size` 建立 `View`，receive 按窗口和序号处理 `Message` 的 `Input`，返回 `Action`。仅 submit 提交文字。组合串在失焦或关闭时清空。预览用 `TextFrame`，正文只显示文字。`Desktop` 需要单独提供，open、present、close 用 fire，无桌面时保留 no_desktop。

**`std.gui`**　用 `editor` 按 `Theme` 建立独立 `Editor`。每条 `Notice` 携带一个 `Event`，`handle` 返回 `Effect`。菜单和按钮共用 `Command`。用 `frame` 生成 `Frame`，其中每个 `Control` 包含 `Rect` 与 `Role`，编辑区按 `Selection` 表示选区。应用串行调用 `Native@1`，先 present，再按 Effect 请求剪贴板或关闭确认。按窗口编号和帧版本核对答复。参考 spec/examples/notebook.x，无 WebView 依赖。

**`std.web`**　`Browser@1` 发送 `Event`。根据宿主 `Source` 的 `Surface` 与 `Document` 用 `connect` 建立 `Gate`。用 `receive` 检查 `Message` 得到 `Decision`。选文件只收 `FileRef`，`finish` 核对当代请求后才交付 `Reply`。失效就 `revoke`。示例见 spec/examples/pages，禁止把网页自报内容当作来源或权限。

**`std.graphics`**　`Graphics@1` 以 `Surface` 打开 `SurfaceId`。按 `Adapter` 与 `Backend` 限定预算，处理 `Event` 和 `Input`。在 `Frame` 里用 `Vertex`、`Draw`、`Pipeline` 和 `Shader` 批量提交，`Queue` 跟踪栅栏。`Compute@1` 单独调度 `Kernel`。

## 24　声音和媒体：`std.voice`、`std.media`

**`std.voice`**　用 `select` 从 `Device` 清单选设备，`Audio@1` 以 `Format` 打开 `StreamId`，区分 `Capture` 的样本、空闲和断开。`usable` 只判断片段格式与非零。`Speech@1` 需要明确的 `Recognizer`。以 `Options` 调用 `begin` 获得 `Session`，按顺序处理 `Signal`，只在 `Step.send` 时提交。`Input@1` 的剪贴板和全局快捷键由 `Controls` 和 `Gesture` 配合平台授权。见 spec/examples/dictation.x。

**`std.media`**　读取已经获准的本机 PDF，可用 `PdfRequest { path, picture, first, last }`，先 `command()`，通过绑定独立解码程序的 `std.process.Program@1` 执行，再用同一请求的 `read_output` 核验 `PdfResult`。页码从 1 开始，文字和 PNG 分别在 pages 和 images。工具只能由受信调用者在用户批准文件后调用。不要让模型直接选择可执行文件或自行放行目录。只需从内存预览时使用下方的 Media。

`Media@1` 按 `Budget` 和 `Extent` 限制 `Codec` 图像与 `Raster`。`PageView` 核对单页。`Style` 产生含 `Glyph` 的 `Layout`。`Output@1` 仅在授权下打印或捕获。`Consent` 指向确切 `Target`，`Shot` 交付前后都要核对。

## 25　设备、凭据和本机通信：`std.devices`、`std.vault`、`std.ipc`

**`std.devices`**　用 `Discovery@1` 取得 `Inventory` 和 `Power`。按 `Event` 与 `Notice` 更新。`Device` 含 `Kind` 和代际。`Ports@1` 按 `Access`、`Channel` 打开 `PortId`，返回 `Read`。`Camera@1` 用 `Capture` 和 `StreamId` 取 `Frame`。`Printer@1` 用原操作号查询 `PrintState`。

**`std.vault`**　`Identity@1` 返回 `Principal`、公开 `Certificate` 或系统随机字节。`Reference` 绑定 `Backend`、代际和 `Binding`，不携带秘密。用 `Credentials@1` 的 `open` 获得 `AccessId` 临时资源，通过 `check` 核对，最后 `close`。`Administration@1` 独立授权，以 `ChangeKind` 区分 `Change` 的迁移和轮换。由 `Journal` 的 `Stage` 和 `plan` 决定下一 `Action`，遇 `Failure` 核实结果。见 spec/examples/profile.x。

**`std.ipc`**　`Links@1` 按 `Backend` 和 `Role` 取得 `LinkId`，`Peer` 只用于观察。`Received` 区分完整消息、超时和正常结束，`frame_length` 检查四字节小端头与 4 MiB 限额。`Views@1` 按 `Source`、`Region`、`Rights` 和 `Sharing` 打开 `ViewId`。`fits` 和 `subrange` 核对范围，`permits` 判断缩权方向。`Destination` 与 `Ticket` 都要由宿主核验，不能通过发送一个数字取得对象。COM 和 D-Bus 各有目标专用包，不直接传原生指针。

## 26　发布和维护：`std.release`、`std.slots`、`std.admin`

**`std.release`**　`locate` 按构建机和目标 `Platform` 选择唯一 `Tool`。按 `Bundle` 分开应用和工具链。`Manifest` 含带 `Kind` 的 `Entry` 与锁定的 `Dependency`，用 `Limits` 预检，失败返回 `Problem`。

单文件应用先用 `member_path` 检查内部路径。用 `member` 从字节生成 `Member`。流式输入每 1 MiB 调用一次 `checksum`，末块按实长，空文件没有块。按实际写入顺序把记录交给 `trailer`，第一项必须是非空的目标机启动模板。最后追加返回的字符串，失败时不发布临时文件。分块摘要只检查损坏，签名和来源由安装端核验。

**`std.slots`**　`Slot` 和 `Proposal` 指明升级目标。`Launcher@1` 读取 `State`、`Phase` 和受信 `Evidence`，结合 `Health` 得出 `Next`。每步核对版本并重新读取。

**`std.admin`**　只读 `Inspector@1` 按 `Source` 和 `Target` 读取 `Sample`、`Status`、`Limit`。`Cursor` 核对 `Batch` 中每条 `Event` 和 `Activity`。维护用独立的 `Maintenance@1`，结合 `State`、`Value` 和 `Change` 核对回执和撤销条件。`Diagnostics@1` 只返回受控报告编号。

## 27　调用 C 写的库：`x abi`

要对照 C 的结构体，按 [C 声明格式](../../../spec/c-abi.md)提供 JSON，用 `x abi 声明.json --target x86_64-pc-windows-msvc` 或 `--target x86_64-unknown-linux-gnu` 查看字段偏移。加 `--emit x` 生成已检查的普通 X 记录，`--emit c-check` 生成应放在原头文件之后的 C11 断言。两目标的 `long` 宽度不同。X 的 `List` 不能直接当 C 内联数组。生成值类型不授予调用原生库的权限。 `--emit c-header` 生成供 C 客户端使用的独立头文件。同步回调只由调用线程在返回前执行。X 通过值接口交给原生适配器，见[回调与导出](../../../spec/c-abi.md#6c11-头文件回调与反向入口)。

格式 2 需要 `records` 和非空 `functions`。按 C 顺序声明 `value`、`bytes` 或 `bytes_or_null` 和对应 `length`、至多一个 `out`。`--emit x` 生成 `NativeApi@1` 的 `uses fire` 成员，输出参数与 int 状态合成 Result。回调仅可生成 JSON 与 C11 校验头。不要将声明当作已可执行的提供方。

`x abi 声明.json --target 目标 --bind 请求.json 库.json` 只生成未授权的计划。系统包请求和库清单按 spec/c-abi.md 第 5 节锁定同一发布者、目标、库摘要、权限和调用边界。普通包不能声明 native fn 或访问指针。

用 `x doctor --json` 核对同目录的 xhost 和 xtest。header_match 只说明头字段通过初筛，不能推断 ABI、版本或授权。见[环境声明](../../../spec/support.md)。

## 28　`std.bigint`、`std.decimal`

算钱用 `Decimal`，不用 `F64`。超出 `I64` 的整数用 `BigInt`。都没有 `+`、`<` 这样的写法，用方法；相等可以用 `==`。

| 模块 | 得到 | 方法 |
|---|---|---|
| `std.bigint` | `of(n: I64)`、`parse(s)` → `Result[BigInt, text.NumErr]` | `add` `sub` `mul` `div` `rem`（`other`）；`div_rem(other)` → `Division`，有 `.quotient`、`.remainder`；`neg()` `abs()` `pow(power: I64)` `pow_mod(power:, modulus:)` `gcd(other)` `compare(other)`（-1、0、1）`is_zero()` `to_i64()` → `Option[I64]`、`text()` |
| `std.decimal` | `of(n: I64)`、`parse(s)` → `Result[Decimal, text.NumErr]`、`of_float(x)` → `Option[Decimal]`、`make(units: BigInt, digits: I64)` | `add` `sub` `mul`（`other`）；`div(other:, digits:)`；`round(digits)` `round_even(digits)` `trunc(digits)`；`neg()` `abs()` `compare(other)` `is_zero()` `is_negative()` `to_i64()` `to_float()`；`text()` 不带多余的 0，`fixed(2)` 正好两位 |

```x
use std.decimal
use std.text

fn total(prices: List[String]) -> Result[String, text.NumErr] {
    var sum = decimal.of(0)
    for p in prices {
        set sum = sum.add(decimal.parse(p)?)
    }
    return ok(sum.fixed(2))
}
```

## 29　`std.args`、`std.cli`

读命令行参数，帮助自动写，不要自己拆 `argv`：

```x
use std.args
use std.cli

/// 一个命令和它的子命令。
fn app() -> args.Command {
    const out = args.value(name: "output", about: "Where to write.").short('o').default("out.txt")
    const files = args.input(name: "file", about: "Files to read.").required().many()
    return args.command(
        name: "pics",
        about: "Handles pictures.",
        args: [args.flag(name: "verbose", about: "Say more.").short('v')],
    ).version("1.0.0").with([
        args.command(name: "pack", about: "Packs files.", args: [out, files]),
        args.command(name: "list", about: "Lists files.", args: []),
    ])
}

fn run(argv: List[String], term: Bool) -> Result[String, args.Stop] {
    const got = app().parse(argv)?
    const head = cli.paint(s: got.command, style: cli.Style.green, on: term)
    if got.command != "pack" {
        return ok("\{head}\n")
    }
    const rows = got.all("file").enumerate().map(|f| ["\{f.index + 1}", f.value])
    return ok("\{head}\n\{cli.table(rows)}")
}
```

- 声明，得到 `Arg`：`flag`（开关）、`value`（跟文字）、`number`（跟 `I64`）、`input`（位置参数），补充用 `.short('x')`、`.default("…")`、`.required()`、`.many()`。命令，得到 `Command`：`command(name:, about:, args:)`、`.version("…")`、`.with([子命令])`、`.help()`。
- 结果 `Parsed`：`.command`（子命令，套着的是 `remote add`）、`has(名字)`、`count(名字)`、`get(名字)` → `Option[String]`、`number(名字)` → `Option[I64]`、`all(名字)` → `List[String]`。没有声明过的名字会断线。
- `err(Stop)` 有 `.message`、`.code`：`code` 是 0（帮助、版本）时写到标准输出，是 2 时写到标准错误，然后用它退出。

`std.cli`：`paint(s:, style:, on:)`，`Style` 有 `bold` `dim` `italic` `underline` `red` `green` `yellow` `blue` `magenta` `cyan` `gray`；`bar(done:, total:, width:)`；`progress(label:, done:, total:)` 就地更新的一行；`cells(s)` 占几格；`table(rows: List[List[String]])`。`Terminal@1` 的成员：`print(s)`、`print_error(s)`（都不自动换行）、`write(data: Bytes)`、`read_line()` → `Option[String]`、`read(max)` → `Bytes`、`is_terminal()`。测试用 `testing.FakeTerminal`。

**命令行程序**：`x.pack` 里写一行 `start Main.main`，`Main` 是本包的线，写 `need term: cli.Terminal@1`，`main` 是它的工具，只有一个 `List[String]` 参数，返回 `I64`（退出码）、`Result[Unit, E]`（`err` 写到标准错误，退出码 1）或者什么都不返回。运行：`x run 目录 -- 参数...`。
