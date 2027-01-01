// 标准库 std.text：字符串（spec/std.md 第 4 节）。String 自带的方法见 types.md 附录 A。

use std.collections
use std.math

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
    return concat(parts: parts, sep: sep)
}

/// 同 `join`：先算出总长度，只分配一次。
native fn concat(parts: List[String], sep: String) -> String

/// `s` 重复 `times` 次。`times` 不是正数时是空串。
pub fn repeat(s: String, times: I64) -> String {
    var parts: List[String] = []
    var n = 0
    while n < times {
        parts.push(s)
        set n = n + 1
    }
    return join(parts: parts, sep: "")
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
    var out: List[Char] = []
    var i = 0
    for c in s.chars() {
        if i >= start and i < end {
            out.push(c)
        }
        set i = i + 1
    }
    return from_chars(out)
}

/// 把字符连成字符串。
pub fn from_chars(chars: List[Char]) -> String {
    var parts: List[String] = []
    for c in chars {
        parts.push("\{c}")
    }
    return join(parts: parts, sep: "")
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

/// 小数按固定的位数写出，多出来的四舍五入：`fixed(x: 12.5, digits: 2)` 是 `12.50`。`digits` 是负数时取整到十位、百位……：-2 是整百。
/// 看的是这个数写出来的样子，所以 `1.005` 取两位是 `1.01`。结果是 0 时不带负号；`nan`、`inf`、`-inf` 原样写出。
pub fn fixed(x: F64, digits: I64) -> String {
    const shown = "\{x}"
    if shown.contains("n") {
        return shown
    }
    // 不看符号的话，x 等于 whole 除以 10 的 scale 次方。最多 17 位数字，I64 放得下。
    const pieces = replace(s: shown, old: "-", new: "").split(sep: "e")
    const mantissa = pieces[0].split(sep: ".")
    const fraction = mantissa.get(1).unwrap_or("")
    const whole = parse_int("\{mantissa[0]}\{fraction}").unwrap_or(0)
    var scale = fraction.len()
    if pieces.len() > 1 {
        // 指数的负号上面去掉了，看原来的写法。
        const power = parse_int(pieces[1]).unwrap_or(0)
        if shown.contains("e-") {
            set scale = scale + power
        } else {
            set scale = scale - power
        }
    }
    const rounded = shift(whole: whole, places: scale - digits)
    if rounded == "0" and digits <= 0 {
        return "0"
    }
    var sign = ""
    if shown.starts_with("-") {
        set sign = "-"
    }
    if digits <= 0 {
        const zeros = repeat(s: "0", times: -digits)
        return "\{sign}\{rounded}\{zeros}"
    }
    if rounded == "0" {
        set sign = ""
    }
    const full = pad_left(s: rounded, width: digits + 1, fill: '0')
    const point = full.len() - digits
    return "\{sign}\{slice(s: full, start: 0, end: point)}.\{slice(s: full, start: point, end: full.len())}"
}

/// `whole` 除以 10 的 `places` 次方，四舍五入成整数的写法。
fn shift(whole: I64, places: I64) -> String {
    if whole == 0 or places > 18 {
        return "0"
    }
    if places <= 0 {
        const zeros = repeat(s: "0", times: -places)
        return "\{whole}\{zeros}"
    }
    var unit = 1
    for i in 0..places {
        set unit = unit * 10
    }
    const rest = whole % unit
    if rest * 2 >= unit {
        return "\{(whole / unit) + 1}"
    }
    return "\{whole / unit}"
}

/// 给数字的写法加上千分位的逗号：`1234567.5` 变成 `1,234,567.5`。只看开头的整数部分，后面的原样留着；开头不是数字时原样返回。
/// s: 整数写成 `"\{n}"`，小数先用 `fixed` 写出
pub fn thousands(s: String) -> String {
    var digits: List[Char] = []
    var sign = ""
    var rest: List[Char] = []
    for c in s.chars() {
        if rest.is_empty() and code(c) >= 48 and code(c) <= 57 {
            digits.push(c)
        } else if rest.is_empty() and digits.is_empty() and sign.is_empty() and (
            c == '-'
            or c == '+'
        ) {
            set sign = "\{c}"
        } else {
            rest.push(c)
        }
    }
    var out: List[Char] = []
    for i in 0..digits.len() {
        if i > 0 and (digits.len() - i) % 3 == 0 {
            out.push(',')
        }
        out.push(digits[i])
    }
    return "\{sign}\{from_chars(out)}\{from_chars(rest)}"
}

/// 在左边补 `fill`，补到 `width` 个字符，数字对齐、前面补零时用。已经够长时原样返回。
pub fn pad_left(s: String, width: I64, fill: Char) -> String {
    const more = repeat(s: "\{fill}", times: width - s.chars().len())
    return "\{more}\{s}"
}

/// 在右边补 `fill`，补到 `width` 个字符。已经够长时原样返回。
pub fn pad_right(s: String, width: I64, fill: Char) -> String {
    const more = repeat(s: "\{fill}", times: width - s.chars().len())
    return "\{s}\{more}"
}

/// `part` 最后一次出现的位置（字节偏移）；没有时是 `none`。`part` 是空串时是 `s` 的长度。
pub fn rfind(s: String, part: String) -> Option[I64] {
    if part.is_empty() {
        return some(s.len())
    }
    const b = s.bytes()
    const p = part.bytes()
    var i = b.len() - p.len()
    while i >= 0 {
        if b[i] == p[0] and b.slice(start: i, end: i + p.len()) == p {
            return some(i)
        }
        set i = i - 1
    }
    return none
}

/// 在第一个 `sep` 处切成两段，`sep` 不留下。没有 `sep` 时是 `none`。
pub fn split_once(s: String, sep: String) -> Option[collections.Pair[String, String]] {
    const at = find(s: s, part: sep)?
    const b = s.bytes()
    const left = decode_lossy(b.slice(start: 0, end: at))
    const right = decode_lossy(b.slice(start: at + sep.len(), end: b.len()))
    return some(collections.pair(left: left, right: right))
}

/// 去掉开头的 `prefix`。不是以它开头时是 `none`。
pub fn strip_prefix(s: String, prefix: String) -> Option[String] {
    if not s.starts_with(prefix) {
        return none
    }
    const b = s.bytes()
    return some(decode_lossy(b.slice(start: prefix.len(), end: b.len())))
}

/// 去掉末尾的 `suffix`。不是以它结尾时是 `none`。
pub fn strip_suffix(s: String, suffix: String) -> Option[String] {
    if not s.ends_with(suffix) {
        return none
    }
    const b = s.bytes()
    return some(decode_lossy(b.slice(start: 0, end: b.len() - suffix.len())))
}

/// 把整数写成 `base` 进制，字母用小写，负数带 `-`：`to_base(n: 255, base: 16)` 是 `ff`。`base` 不在 2 到 36 之间时断线。
pub fn to_base(n: I64, base: I64) -> String {
    if base < 2 or base > 36 {
        fail("to_base: base must be from 2 to 36")
    }
    if n == 0 {
        return "0"
    }
    const digits = "0123456789abcdefghijklmnopqrstuvwxyz".chars()
    var out: List[Char] = []
    var rest = n
    while rest != 0 {
        // 负数一直按负数算：最小的 I64 没有对应的正数。
        var d = rest % base
        if d < 0 {
            set d = -d
        }
        out.push(digits[d])
        set rest = rest / base
    }
    if n < 0 {
        out.push('-')
    }
    return from_chars(out.reversed())
}

/// 同 `to_base(n: n, base: 16)`。
pub fn hex(n: I64) -> String {
    return to_base(n: n, base: 16)
}

/// 把 `base` 进制的写法转成整数：字母不分大小写，开头可以有一个 `+` 或 `-`，不带 `0x` 这样的开头。`base` 不在 2 到 36 之间时断线。
pub fn parse_base(s: String, base: I64) -> Result[I64, NumErr] {
    if base < 2 or base > 36 {
        fail("parse_base: base must be from 2 to 36")
    }
    const b = s.bytes()
    if b.is_empty() {
        return err(NumErr.empty)
    }
    var i = 0
    const minus = b[0] == 45
    if minus or b[0] == 43 {
        set i = 1
    }
    if i == b.len() {
        return err(NumErr.invalid)
    }
    var n: I64 = 0
    var over = false
    while i < b.len() {
        const d = digit(b[i])
        if d >= base {
            return err(NumErr.invalid)
        }
        // 按负数累加，最小的 I64 才放得下。超出以后还要看完后面的字对不对。
        if not over {
            match n.checked_mul(base).and_then(|x| x.checked_sub(d)) {
                some(x) => {
                    set n = x
                }
                none => {
                    set over = true
                }
            }
        }
        set i = i + 1
    }
    if over or (not minus and n == math.min_i64) {
        return err(NumErr.out_of_range)
    }
    if minus {
        return ok(n)
    }
    return ok(-n)
}

/// 一个字节当作数字是几；不是数字、字母时是 99。
fn digit(c: U8) -> I64 {
    const n: I64 = widen(c)
    return match c {
        48..=57 => n - 48
        65..=90 => n - 55
        97..=122 => n - 87
        _ => 99
    }
}

/// 按空白分成词，再排成每行最多 `width` 个字符。一个词比 `width` 长时自己占一行。原来的换行保留，每段分开排。
pub fn wrap_lines(s: String, width: I64) -> List[String] {
    var out: List[String] = []
    for part in lines(s) {
        var line = ""
        var used = 0
        for w in words(part) {
            const n = w.chars().len()
            if used == 0 {
                set line = w
                set used = n
            } else if used + 1 + n <= width {
                set line = "\{line} \{w}"
                set used = used + 1 + n
            } else {
                out.push(line)
                set line = w
                set used = n
            }
        }
        out.push(line)
    }
    return out
}

/// 按空白切开，不留空的：`"  a  b "` 是 `["a", "b"]`。
pub fn words(s: String) -> List[String] {
    var out: List[String] = []
    var b: List[Char] = []
    for c in s.chars() {
        if is_space(c) {
            if not b.is_empty() {
                out.push(from_chars(b))
                b.clear()
            }
        } else {
            b.push(c)
        }
    }
    if not b.is_empty() {
        out.push(from_chars(b))
    }
    return out
}

/// 每个词的第一个字符变成大写，其余变成小写，空白原样留着。
pub fn title(s: String) -> String {
    var out: List[String] = []
    var start = true
    for c in s.chars() {
        const one = "\{c}"
        if is_space(c) {
            out.push(one)
            set start = true
        } else if start {
            out.push(one.upper())
            set start = false
        } else {
            out.push(one.lower())
        }
    }
    return join(parts: out, sep: "")
}

/// 字符倒过来排。带附加符号的字母、表情会拆散，不想拆散时把 `graphemes` 的结果倒过来。
pub fn reverse(s: String) -> String {
    return from_chars(s.chars().reversed())
}

/// 是不是字母：各国文字的字母、汉字、假名都算，数字、标点、表情不算。
pub native fn is_letter(c: Char) -> Bool

/// 是不是十进制数字。别国文字的数字（`٣`）也算，`²`、`Ⅷ` 不算；只认 `0` 到 `9` 时自己比较。
pub native fn is_digit(c: Char) -> Bool

/// 是不是空白，和 `trim` 去掉的一样。换行、全角空格也算。
pub native fn is_space(c: Char) -> Bool

/// 是不是大写字母。汉字这样不分大小写的，这个和 `is_lower` 都是 false。
pub native fn is_upper(c: Char) -> Bool

/// 是不是小写字母。
pub native fn is_lower(c: Char) -> Bool

/// 按看得见的一个字切开：带附加符号的字母、由几个字符拼成的表情不拆散。接起来和 `s` 一样。
pub native fn graphemes(s: String) -> List[String]

/// 规范化成 NFC：看上去一样的字写成同一种，能合成一个字符的合起来。存文字、比较文字以前用这个。
pub fn nfc(s: String) -> String {
    return normalize(s: s, form: 0)
}

/// 规范化成 NFD：同 `nfc`，但是都拆开，`é` 是 `e` 加一个附加符号。
pub fn nfd(s: String) -> String {
    return normalize(s: s, form: 1)
}

/// 规范化成 NFKC：同 `nfc`，并且把全角字母、连写这样的变体换成普通的写法。搜索时用，会丢掉区别。
pub fn nfkc(s: String) -> String {
    return normalize(s: s, form: 2)
}

/// 规范化成 NFKD：同 `nfkc`，但是都拆开。
pub fn nfkd(s: String) -> String {
    return normalize(s: s, form: 3)
}

/// `form` 是 0 到 3。
native fn normalize(s: String, form: I64) -> String
