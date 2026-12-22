// 标准库 std.encode：字节和文字互相转换（spec/std.md 第 14 节）。

use std.text

/// Base64 写法，标准字母表，末尾用 `=` 补齐。
pub fn base64(b: Bytes) -> String {
    return sixes(b: b, plus: 43, slash: 47, pad: true)
}

/// 能放进网址、文件名的 Base64 写法：用 `-`、`_` 代替 `+`、`/`，末尾不补 `=`。
pub fn base64_url(b: Bytes) -> String {
    return sixes(b: b, plus: 45, slash: 95, pad: false)
}

/// 读 Base64，两种字母表都认，末尾的 `=` 可以不写。写法不对、里面有空格或换行时是 `none`。
pub fn from_base64(s: String) -> Option[Bytes] {
    const all = s.bytes().list()
    var n = all.len()
    if n % 4 == 0 and s.ends_with("==") {
        set n = n - 2
    } else if n % 4 == 0 and s.ends_with("=") {
        set n = n - 1
    }
    if n % 4 == 1 {
        return none
    }
    var out: List[U8] = []
    // 上一个字符剩下的位。
    var rest: U8 = 0
    for i in 0..n {
        const v = six(all[i])
        if v == 255 {
            return none
        }
        match i % 4 {
            0 => {
                set rest = v * 4
            }
            1 => {
                out.push(rest + (v / 16))
                set rest = (v % 16) * 16
            }
            2 => {
                out.push(rest + (v / 4))
                set rest = (v % 4) * 64
            }
            _ => {
                out.push(rest + v)
                set rest = 0
            }
        }
    }
    // 多出来的位要是 0，否则同样的字节会有几种写法。
    if n % 4 != 0 and rest != 0 {
        return none
    }
    return some(Bytes.of(out))
}

/// 十六进制写法，每个字节两位，小写。
pub fn hex(b: Bytes) -> String {
    var out: List[U8] = []
    for v in b.list() {
        out.push(digit(n: v / 16, ten: 97))
        out.push(digit(n: v % 16, ten: 97))
    }
    return ascii(out)
}

/// 读十六进制，大小写都认。位数是单数、有别的字符时是 `none`。
pub fn from_hex(s: String) -> Option[Bytes] {
    const all = s.bytes().list()
    if all.len() % 2 == 1 {
        return none
    }
    var out: List[U8] = []
    for i in 0..all.len() / 2 {
        const v = pair(all: all, at: i * 2)?
        out.push(v)
    }
    return some(Bytes.of(out))
}

/// 网址里一个部分的写法：字母、数字和 `-` `.` `_` `~` 以外的，都写成 `%` 加两位十六进制。
/// 用在查询参数的名字、值和一段路径上，不要用在整个网址上。
pub fn percent(s: String) -> String {
    var out: List[U8] = []
    for v in s.bytes().list() {
        if plain(v) {
            out.push(v)
        } else {
            out.push(37)
            out.push(digit(n: v / 16, ten: 65))
            out.push(digit(n: v % 16, ten: 65))
        }
    }
    return ascii(out)
}

/// 读 `%` 写法。`%` 后面不是两位十六进制，或者结果不是合法的 UTF-8 时是 `none`。`+` 原样保留，不当作空格。
pub fn from_percent(s: String) -> Option[String] {
    const all = s.bytes().list()
    const n = all.len()
    var out: List[U8] = []
    var i = 0
    while i < n {
        const v = all[i]
        if v != 37 {
            out.push(v)
            set i = i + 1
        } else if i + 2 < n {
            const code = pair(all: all, at: i + 1)?
            out.push(code)
            set i = i + 3
        } else {
            return none
        }
    }
    return text.decode(Bytes.of(out))
}

/// 每三个字节写成四个字符。
fn sixes(b: Bytes, plus: U8, slash: U8, pad: Bool) -> String {
    var out: List[U8] = []
    const all = b.list()
    const n = all.len()
    // 上一个字节剩下的位。
    var rest: U8 = 0
    for i in 0..n {
        const v = all[i]
        match i % 3 {
            0 => {
                out.push(letter(n: v / 4, plus: plus, slash: slash))
                set rest = (v % 4) * 16
            }
            1 => {
                out.push(letter(n: rest + (v / 16), plus: plus, slash: slash))
                set rest = (v % 16) * 4
            }
            _ => {
                out.push(letter(n: rest + (v / 64), plus: plus, slash: slash))
                out.push(letter(n: v % 64, plus: plus, slash: slash))
            }
        }
    }
    if n % 3 != 0 {
        out.push(letter(n: rest, plus: plus, slash: slash))
        if pad {
            for i in n % 3..3 {
                out.push(61)
            }
        }
    }
    return ascii(out)
}

/// 6 位的数对应的字符。
fn letter(n: U8, plus: U8, slash: U8) -> U8 {
    if n < 26 {
        return n + 65
    }
    if n < 52 {
        return n + 71
    }
    if n < 62 {
        return n - 4
    }
    if n == 62 {
        return plus
    }
    return slash
}

/// 字符对应的 6 位的数；不是 Base64 的字符时是 255。
fn six(c: U8) -> U8 {
    if c >= 65 and c <= 90 {
        return c - 65
    }
    if c >= 97 and c <= 122 {
        return c - 71
    }
    if c >= 48 and c <= 57 {
        return c + 4
    }
    if c == 43 or c == 45 {
        return 62
    }
    if c == 47 or c == 95 {
        return 63
    }
    return 255
}

/// 一位十六进制数的字符。`ten` 是 10 的写法：97 是 `a`，65 是 `A`。
fn digit(n: U8, ten: U8) -> U8 {
    if n < 10 {
        return n + 48
    }
    return n - 10 + ten
}

/// 从 `at` 开始的两位十六进制数。
fn pair(all: List[U8], at: I64) -> Option[U8] {
    const a = four(all[at])
    const b = four(all[at + 1])
    if a == 255 or b == 255 {
        return none
    }
    return some((a * 16) + b)
}

/// 一位十六进制字符对应的数；不是时是 255。
fn four(c: U8) -> U8 {
    if c >= 48 and c <= 57 {
        return c - 48
    }
    if c >= 97 and c <= 102 {
        return c - 87
    }
    if c >= 65 and c <= 70 {
        return c - 55
    }
    return 255
}

/// 在网址里可以原样写。
fn plain(c: U8) -> Bool {
    const letters = (c >= 97 and c <= 122) or (c >= 65 and c <= 90) or (c >= 48 and c <= 57)
    return letters or c == 45 or c == 46 or c == 95 or c == 126
}

/// 只有 ASCII 的一列字节变成文字。
fn ascii(b: List[U8]) -> String {
    return text.decode_lossy(Bytes.of(b))
}
