# 4　出错怎么办

X 没有空值，也没有异常。可能没有的东西、可能失败的事，都写在类型里，不处理就编译不过。

## `Option`：可能没有

`Option[T]` 是 `some(值)` 或 `none`。

```x
fn find_phone(book: Map[String, String], name: String) -> String {
    const phone = book.get(name) else {
        return "没有 \{name} 的电话"
    }
    return phone
}

fn first_or_zero(xs: List[I64]) -> I64 {
    return xs.first().unwrap_or(0)
}
```

```x 语句
var jobs = [1, 2]
const first = if const n = jobs.first() { n } else { 0 }
log("\{first}")
while const job = jobs.pop() {
    log("\{job}")
}
```

`if const` 和 `while const` 从 `Option` 中取值。遇到 `some` 才进入分支，名字只在该分支里可用，不能修改。循环每次重新求值，遇到 `none` 就结束。

还可以这样处理：

- `const x = ... else { ... }`：没有时执行大括号里的代码，最后必须离开（`return`、`break`、`continue` 或 `fail`）。
- `unwrap_or(默认值)`：没有时用默认值。
- `match`：分开处理 `some(v)` 和 `none`。
- `map(|v| ...)`：有值时换成别的，没有时还是没有。
- `?`：没有时，让整个函数也返回 `none`。函数自己的返回类型要是 `Option`。

## `Result`：可能失败

`Result[T, E]` 是 `ok(结果)` 或 `err(原因)`。原因通常用 `choice` 定义，把可能的失败一一列出来。

```x
use std.text

/// 年龄填得不对。
pub choice AgeErr {
    /// 没有填。
    empty
    /// 不是数字。
    not_number
    /// 不合理。
    out_of_range(value: I64)
}

fn parse_age(input: String) -> Result[I64, AgeErr] {
    const s = input.trim()
    if s.is_empty() {
        return err(AgeErr.empty)
    }
    const n = text.parse_int(s) else {
        return err(AgeErr.not_number)
    }
    if n < 0 or n > 150 {
        return err(AgeErr.out_of_range(value: n))
    }
    return ok(n)
}

/// 两个人的年龄差。
fn gap(a: String, b: String) -> Result[I64, AgeErr] {
    const x = parse_age(a)?
    const y = parse_age(b)?
    return ok(x - y)
}

fn show(a: String, b: String) -> String {
    return match gap(a: a, b: b) {
        ok(n) => "相差 \{n} 岁"
        err(out_of_range(v)) => "\{v} 岁不合理"
        err(e) => "填得不对：\{e}"
    }
}
```

**`?` 是最常用的写法**：成功就取出结果，失败就让整个函数返回这个失败。一个函数可能有几种失败时，用 `|` 并列：`Result[I64, AgeErr | NetErr]`。两种失败里有同名的分支时，`match` 里写出类型：`err(AgeErr.empty)`。

想先看看原因再离开，写 `else |e|`：

```x
use std.text

fn count_or_zero(input: String) -> I64 {
    const n = text.parse_int(input) else |e| {
        log("数量填得不对：\{e}")
        return 0
    }
    return n
}
```

用到的函数失败的原因和自己的不一样时，用 `map_err` 换成自己的，再写 `?`：

```x
use std.text

/// 读不出价格。
pub choice PriceErr {
    /// 没有写。
    missing
    /// 写得不对。
    bad(input: String)
}

fn price(row: Map[String, String]) -> Result[I64, PriceErr] {
    const raw = row.get("price").ok_or(PriceErr.missing)?
    const n = text.parse_int(raw).map_err(|e| PriceErr.bad(raw))?
    return ok(n)
}
```

几点补充：

- 返回 `Result` 的函数里，不能对 `Option` 用 `?`，反过来也不行。用 `ok_or(原因)` 把 `Option` 变成 `Result`，用 `ok()` 把 `Result` 变成 `Option`。
- 两种现成的错误直接写名字：`err(OverBudget)` 是[花钱超了预算](06-effects.md)，`err(RangeErr)` 是数字装不下。
- `load() ? "读配置"` 这种写法可以在 `?` 后面加一句说明，给看代码的人看。现在运行时不显示它，要让用户看到，就自己定义错误。

`Result` 不能不理：调用了可能失败的函数却不看结果，编译器会报错。

## `fail`：程序写错了

```x
fn percent(part: I64, whole: I64) -> I64 {
    if whole <= 0 {
        fail("whole 必须大于 0，现在是 \{whole}")
    }
    return (part * 100) / whole
}
```

`fail` 让整根线停下，叫做**断线**：它做过的可撤销的操作全部撤回，别的线不受影响。列表越界、除以零、整数超出范围也会断线。断线的原因里有文件和行号，例如 `ledger.x:42：列表的下标越界`，照着去改那一行。

怎么选：

| 情况 | 用 |
|---|---|
| 查不到、没填 | `Option` |
| 网络不通、用户填错、余额不足 | `Result` |
| 照理不可能发生，发生就是程序写错了 | `fail` |
