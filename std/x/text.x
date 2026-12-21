// 标准库 std.text：字符串（spec/std.md 第 4 节）。String 自带的方法见 types.md 附录 A。

/// 字符串不是合法的数。
pub choice NumErr {
    /// 是空串。
    empty
    /// 写法不对。
    invalid
    /// 超出了结果类型的范围。
    out_of_range
}

/// 把 `parts` 用 `sep` 连起来。
pub fn join(parts: List[String], sep: String) -> String {
    var out = ""
    var first = true
    for p in parts {
        if first {
            set out = p
            set first = false
        } else {
            set out = "\{out}\{sep}\{p}"
        }
    }
    return out
}

/// `s` 重复 `times` 次。`times` 不是正数时是空串。
pub fn repeat(s: String, times: I64) -> String {
    var out = ""
    var n = 0
    while n < times {
        set out = "\{out}\{s}"
        set n = n + 1
    }
    return out
}

/// 把 `s` 里所有的 `old` 换成 `new`。`old` 是空串时原样返回。
pub fn replace(s: String, old: String, new: String) -> String {
    if old.is_empty() {
        return s
    }
    return join(parts: s.split(sep: old), sep: new)
}

/// `part` 第一次出现的位置（字节偏移）；没有时是 `none`。`part` 是空串时是 `some(0)`。
pub fn find(s: String, part: String) -> Option[I64] {
    if part.is_empty() {
        return some(0)
    }
    if not s.contains(part) {
        return none
    }
    const pieces = s.split(sep: part)
    return some(pieces[0].len())
}

/// 按行切开。行尾的 `\n` 或 `\r\n` 不算在行里；最后一行后面的换行不会多出一个空行。空串没有行。
pub fn lines(s: String) -> List[String] {
    var out: List[String] = []
    if s.is_empty() {
        return out
    }
    const pieces = join(parts: s.split(sep: "\r\n"), sep: "\n").split(sep: "\n")
    const n = pieces.len()
    var i = 0
    for p in pieces {
        set i = i + 1
        if i == n and p.is_empty() {
            break
        }
        out.push(p)
    }
    return out
}

/// 第 `start` 到 `end`（不含）个字符组成的字符串，按字符（Unicode 标量值）从 0 数。超出范围的部分忽略。
pub fn slice(s: String, start: I64, end: I64) -> String {
    var out = ""
    var i = 0
    for c in s.chars() {
        if i >= start and i < end {
            set out = "\{out}\{c}"
        }
        set i = i + 1
    }
    return out
}

/// 把字符连成字符串。
pub fn from_chars(chars: List[Char]) -> String {
    var out = ""
    for c in chars {
        set out = "\{out}\{c}"
    }
    return out
}

/// 字符的码点。
pub native fn code(c: Char) -> U32

/// 码点对应的字符；不是 Unicode 标量值（大于 0x10FFFF，或在 0xD800 到 0xDFFF 之间）时是 `none`。
pub fn from_code(n: U32) -> Option[Char] {
    if n > 0x10FFFF or (n >= 0xD800 and n <= 0xDFFF) {
        return none
    }
    return some(char_of(n))
}

/// 不检查地把码点当作字符。
native fn char_of(n: U32) -> Char

/// 把十进制整数的写法转成 `I64`：开头可以有一个 `+` 或 `-`，不能有空白和 `_`。
pub fn parse_int(s: String) -> Result[I64, NumErr] {
    if s.is_empty() {
        return err(NumErr.empty)
    }
    var neg = false
    var i = 0
    var digits = 0
    // 用负数累加，I64 的最小值也能表示。
    var acc: I64 = 0
    for c in s.chars() {
        if i == 0 and (c == '-' or c == '+') {
            set neg = c == '-'
        } else {
            const k = code(c)
            if k < 48 or k > 57 {
                return err(NumErr.invalid)
            }
            const d: I64 = widen(k - 48)
            if acc < (-9223372036854775808 + d) / 10 {
                return err(NumErr.out_of_range)
            }
            set acc = (acc * 10) - d
            set digits = digits + 1
        }
        set i = i + 1
    }
    if digits == 0 {
        return err(NumErr.invalid)
    }
    if neg {
        return ok(acc)
    }
    if acc == -9223372036854775808 {
        return err(NumErr.out_of_range)
    }
    return ok(-acc)
}

/// 把小数的写法转成 `F64`：`[+-]` 加上 `12`、`1.5`、`2.5e-3` 这样的写法，或者 `inf`、`+inf`、`-inf`、`nan`（只认小写）。
/// 太大的数是正负无穷，不算错误。
pub fn parse_float(s: String) -> Result[F64, NumErr] {
    if s.is_empty() {
        return err(NumErr.empty)
    }
    if not float_ok(s) {
        return err(NumErr.invalid)
    }
    return ok(float_of(s))
}

/// `s` 是不是 `parse_float` 接受的写法。
native fn float_ok(s: String) -> Bool

/// 把 `float_ok` 接受的写法转成 `F64`（最近的值）。
native fn float_of(s: String) -> F64

/// 把 UTF-8 字节解码成文本；每一段不合法的字节换成一个 U+FFFD。
/// b: 字节
pub native fn decode_lossy(b: Bytes) -> String

/// 把 UTF-8 字节解码成文本；不是合法的 UTF-8 时返回 none。
/// b: 字节
pub fn decode(b: Bytes) -> Option[String] {
    if utf8_ok(b) {
        return some(decode_lossy(b))
    }
    return none
}

/// `b` 是不是合法的 UTF-8。
native fn utf8_ok(b: Bytes) -> Bool
