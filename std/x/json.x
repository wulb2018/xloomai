// 标准库 std.json：JSON 的解析、生成和有类型的解码（spec/std.md 第 9 节）。编码规则和工具的参数一样（spec/agent.md 第 2 节）。
//
// `decode`、`encode` 由编译器按实际的类型生成代码，直接在文本和 X 的值之间转换；生成的代码调用这里的 `Cursor` 的方法。

use std.text as txt
use std.time

/// 任意的 JSON。事先知道结构时，直接用 `decode` 解码成自己的类型，不需要它。
pub choice Value {
    /// `null`。
    null
    /// `true`、`false`。
    bool(value: Bool)
    /// `I64` 放得下的整数。
    int(value: I64)
    /// 带小数点或指数的数。
    float(value: F64)
    /// `int`、`float` 都放不下的数，保留原来的写法。
    big(text: String)
    /// 字符串。
    string(value: String)
    /// 数组。
    list(items: List[Value])
    /// 对象，按原来的先后顺序。
    object(fields: Map[String, Value])
}

/// 解码失败的原因。`path` 是出错的位置，例如 `$.users[2].name`；`$` 是最外层。
pub choice JsonErr {
    /// 不是合法的 JSON。行、列从 1 数起，列按字符数。
    syntax(line: I64, column: I64, reason: String)
    /// 缺少字段。
    missing(path: String)
    /// 多余的字段（只有 `decode_strict` 报）。
    unknown(path: String)
    /// 同一个键写了两次。
    duplicate(path: String)
    /// 类型不对：`want` 是要的，`got` 是实际的。
    wrong_type(path: String, want: String, got: String)
    /// 类型对，但是值或长度不在 `want` 的范围里。
    out_of_range(path: String, want: String)
}

/// 解析任意的 JSON。
/// text: JSON 文本
pub fn parse(text: String) -> Result[Value, JsonErr] {
    return decode(text)
}

/// 解码成类型 `T`，类型上的范围和长度限制也检查。`T` 里没有的字段忽略。
/// text: JSON 文本
pub native fn decode[T: Json](text: String) -> Result[T, JsonErr]

/// 同 `decode`，但是有多余的字段时报 `unknown`，和工具参数的检查一样。
/// text: JSON 文本
pub native fn decode_strict[T: Json](text: String) -> Result[T, JsonErr]

/// 编码成紧凑的 JSON，不带空白。
/// value: 要编码的值
pub native fn encode[T: Json](value: T) -> String

/// 编码成给人看的 JSON：每项一行，缩进两格。
/// value: 要编码的值
pub fn pretty[T: Json](value: T) -> String {
    return indent(encode(value))
}

/// 换成 `Value`。
/// value: 要转换的值
pub fn to_value[T: Json](value: T) -> Value {
    const v = parse(encode(value)) else |e| {
        fail("json.to_value: \{e}")
    }
    return v
}

/// 把 `Value` 换成类型 `T`，规则同 `decode`。
/// value: 要转换的值
pub fn from_value[T: Json](value: Value) -> Result[T, JsonErr] {
    return decode(encode(value))
}

/// 取出 `path` 处的值，换成类型 `T`。`path` 的写法同 `JsonErr`：`$.users[2].name`，键里有别的字符时写 `$["a b"]`。
/// 路径上没有这一项时：`T` 是 `Option` 就返回 `none`，否则报 `missing`。
/// value: 从哪里取
/// path: 位置
pub fn get[T: Json](value: Value, path: String) -> Result[T, JsonErr] {
    const v = walk(value: value, path: steps(path)?, at: 0) else {
        if is_option[T]() {
            return decode("null")
        }
        return err(JsonErr.missing(path: path))
    }
    return match from_value[T](v) {
        ok(x) => ok(x)
        err(e) => err(rebase(e: e, root: path, drop: 1))
    }
}

// ------------------------------------------------------------ 路径

fn bad_path(path: String, at: I64) -> JsonErr {
    return JsonErr.syntax(
        line: 1,
        column: at + 1,
        reason: "the path of json.get is written wrong: \{path}",
    )
}

/// 路径里的一步。
choice Step {
    key(name: String)
    index(i: I64)
}

/// 把路径拆开。写错的路径总是报错，不管值里有没有前面那几项。
fn steps(path: String) -> Result[List[Step], JsonErr] {
    const n = path.len()
    if n == 0 or byte_at(s: path, at: 0) != 36 {
        return err(bad_path(path: path, at: 0))
    }
    var out: List[Step] = []
    var at = 1
    while at < n {
        const b = byte_at(s: path, at: at)
        const begin = at + 1
        if b == 46 {
            // `.名字`
            var end = begin
            while end < n and word_byte(byte_at(s: path, at: end)) {
                set end = end + 1
            }
            if end == begin {
                return err(bad_path(path: path, at: at))
            }
            out.push(Step.key(cut(s: path, start: begin, end: end)))
            set at = end
        } else {
            // `[2]` 或 `["名 字"]`
            var inside: U8 = 0
            if begin < n {
                set inside = byte_at(s: path, at: begin)
            }
            if b != 91 or not (inside == 34 or (inside >= 48 and inside <= 57)) {
                return err(bad_path(path: path, at: at))
            }
            var c = cursor(text: path, strict: false)
            set c.at = begin
            if inside == 34 {
                out.push(Step.key(c.str()))
            } else {
                out.push(Step.index(c.int(lo: 0, hi: 9223372036854775807)))
            }
            if c.failed() or not c.take(93) {
                return err(bad_path(path: path, at: at))
            }
            set at = c.at
        }
    }
    return ok(out)
}

/// 从第 `at` 步起往里找。
fn walk(value: Value, path: List[Step], at: I64) -> Option[Value] {
    const s = path.get(at) else {
        return some(value)
    }
    const next = match s {
        key(name) => match value {
            object(fields) => fields.get(name)
            _ => none
        }
        index(i) => match value {
            list(items) => items.get(i)
            _ => none
        }
    }
    return match next {
        some(v) => walk(value: v, path: path, at: at + 1)
        none => none
    }
}

/// 能直接写在 `.` 后面的键的字节：字母、数字、`_`，以及 ASCII 以外的。
fn word_byte(b: U8) -> Bool {
    return b >= 128 or b == 95 or (b >= 48 and b <= 57) or (b >= 65 and b <= 90) or (
        b >= 97
        and b <= 122
    )
}

/// 路径里的一段：`.名字` 或 `["名 字"]`。
fn key_step(key: String) -> String {
    var i = 0
    while i < key.len() and word_byte(byte_at(s: key, at: i)) {
        set i = i + 1
    }
    if i == key.len() and i > 0 {
        return ".\{key}"
    }
    return "[\{encode(key)}]"
}

/// 错误的路径去掉开头 `drop` 个字节，前面接上 `root`。
fn rebase(e: JsonErr, root: String, drop: I64) -> JsonErr {
    return match e {
        syntax(line, column, reason) => JsonErr.syntax(line: line, column: column, reason: reason)
        missing(p) => JsonErr.missing(path: joined(root: root, path: p, drop: drop))
        unknown(p) => JsonErr.unknown(path: joined(root: root, path: p, drop: drop))
        duplicate(p) => JsonErr.duplicate(path: joined(root: root, path: p, drop: drop))
        wrong_type(p, want, got) => JsonErr.wrong_type(
            path: joined(root: root, path: p, drop: drop),
            want: want,
            got: got,
        )
        out_of_range(p, want) => JsonErr.out_of_range(
            path: joined(root: root, path: p, drop: drop),
            want: want,
        )
    }
}

fn joined(root: String, path: String, drop: I64) -> String {
    return "\{root}\{cut(s: path, start: drop, end: path.len())}"
}

// ------------------------------------------------------------ 读

/// 读到哪里了。一旦出错，`error` 记下第一个错误，后面的读取都没有意义，调用方尽快返回。
record Cursor {
    text: String
    at: I64
    /// 有几层数组、对象还没有读完。
    depth: I64
    /// 刚进入一层，里面还没有读过。
    fresh: Bool
    strict: Bool
    error: Option[JsonErr]
}

/// 一个数的写法。
record Num {
    text: String
    /// 没有小数点和指数。
    whole: Bool
}

fn cursor(text: String, strict: Bool) -> Cursor {
    return Cursor { text: text, at: 0, depth: 0, fresh: false, strict: strict, error: none }
}

fn (c: Cursor) failed() -> Bool {
    return c.error.is_some()
}

/// 跳过空白，看下一个字节；到了末尾是 -1。
fn (var c: Cursor) peek() -> I64 {
    const n = c.text.len()
    var i = c.at
    while i < n {
        const b = byte_at(s: c.text, at: i)
        if b != 32 and b != 10 and b != 13 and b != 9 {
            set c.at = i
            return widen(b)
        }
        set i = i + 1
    }
    set c.at = n
    return -1
}

/// 记下写法错误，位置是现在读到的地方。
fn (var c: Cursor) syntax(reason: String) {
    if c.failed() {
        return
    }
    var line = 1
    var column = 1
    var i = 0
    while i < c.at and i < c.text.len() {
        const b = byte_at(s: c.text, at: i)
        if b == 10 {
            set line = line + 1
            set column = 1
        } else if b < 128 or b >= 192 {
            set column = column + 1
        }
        set i = i + 1
    }
    set c.error = some(JsonErr.syntax(line: line, column: column, reason: reason))
}

/// 下一个值不是要的类型。
fn (var c: Cursor) wrong(want: String) {
    const b = c.peek()
    if b == -1 {
        c.syntax("the text ends here, but a value is missing")
        return
    }
    var got = ""
    if b == 34 {
        set got = "a string"
    } else if b == 123 {
        set got = "an object"
    } else if b == 91 {
        set got = "an array"
    } else if b == 116 or b == 102 {
        c.bool()
        set got = "a boolean"
    } else if b == 110 {
        c.null()
        set got = "null"
    } else {
        const n = c.number()
        set got = "a fraction"
        if n.whole {
            set got = "an integer"
        }
    }
    c.mismatch(want: want, got: got)
}

fn (var c: Cursor) mismatch(want: String, got: String) {
    if c.failed() {
        return
    }
    set c.error = some(JsonErr.wrong_type(path: "", want: want, got: got))
}

fn (var c: Cursor) out_of_range(want: String) {
    if c.failed() {
        return
    }
    set c.error = some(JsonErr.out_of_range(path: "", want: want))
}

fn (var c: Cursor) missing(key: String) {
    set c.error = some(JsonErr.missing(path: key_step(key)))
}

fn (var c: Cursor) same_key(key: String) {
    set c.error = some(JsonErr.duplicate(path: key_step(key)))
}

/// 键不是字符串的映射：第 `i` 项的键前面已经有了。
fn (var c: Cursor) same_item(i: I64) {
    set c.error = some(JsonErr.duplicate(path: "[\{i}]"))
}

/// 错误出在键 `key` 的值里面。
fn (var c: Cursor) in_key(key: String) {
    c.inside(key_step(key))
}

/// 错误出在第 `i` 项里面。
fn (var c: Cursor) in_index(i: I64) {
    c.inside("[\{i}]")
}

fn (var c: Cursor) inside(step: String) {
    const e = c.error else {
        return
    }
    set c.error = some(rebase(e: e, root: step, drop: 0))
}

/// 读完了：后面只能有空白。有错误时补上路径开头的 `$`。
fn (var c: Cursor) done() {
    if not c.failed() and c.peek() != -1 {
        c.syntax("there is extra text after the value")
    }
    c.inside("$")
}

/// 读固定的词。
fn (var c: Cursor) word(w: String) {
    const end = c.at + w.len()
    if end <= c.text.len() and cut(s: c.text, start: c.at, end: end) == w {
        set c.at = end
        return
    }
    c.syntax("this is not a valid JSON value")
}

/// 下一个值是 `null` 时读掉它。
fn (var c: Cursor) null() -> Bool {
    if c.peek() != 110 {
        return false
    }
    c.word("null")
    return not c.failed()
}

/// `null`，别的都不行。
fn (var c: Cursor) unit() {
    if not c.null() {
        c.wrong("null")
    }
}

fn (var c: Cursor) bool() -> Bool {
    const b = c.peek()
    if b == 116 {
        c.word("true")
        return true
    }
    if b == 102 {
        c.word("false")
    } else {
        c.wrong("a boolean")
    }
    return false
}

fn (var c: Cursor) digits() -> I64 {
    const begin = c.at
    while c.at < c.text.len() {
        const b = byte_at(s: c.text, at: c.at)
        if b < 48 or b > 57 {
            break
        }
        set c.at = c.at + 1
    }
    return c.at - begin
}

/// 现在的字节是不是 `b`；是的话读掉。
fn (var c: Cursor) take(b: U8) -> Bool {
    if c.at < c.text.len() and byte_at(s: c.text, at: c.at) == b {
        set c.at = c.at + 1
        return true
    }
    return false
}

/// 读一个数。前面已经跳过空白。
fn (var c: Cursor) number() -> Num {
    const begin = c.at
    var whole = true
    const neg = c.take(45)
    const zero = c.take(48)
    const n = c.digits()
    if zero and n > 0 {
        set c.at = begin
        c.syntax("a number cannot start with an extra 0")
    } else if not zero and n == 0 {
        if neg {
            c.syntax("expected a digit after the minus sign")
        } else {
            c.syntax("this is not a valid JSON value")
        }
    }
    if c.take(46) {
        set whole = false
        if c.digits() == 0 {
            c.syntax("expected a digit after the decimal point")
        }
    }
    if c.take(101) or c.take(69) {
        set whole = false
        if not c.take(43) {
            c.take(45)
        }
        if c.digits() == 0 {
            c.syntax("expected a digit in the exponent")
        }
    }
    return Num { text: cut(s: c.text, start: begin, end: c.at), whole: whole }
}

fn number_next(b: I64) -> Bool {
    return b == 45 or (b >= 48 and b <= 57)
}

/// 读一个整数的写法；不是整数时记下错误，返回空串。
fn (var c: Cursor) whole() -> String {
    if not number_next(c.peek()) {
        c.wrong("an integer")
        return ""
    }
    const n = c.number()
    if c.failed() {
        return ""
    }
    if not n.whole {
        c.mismatch(want: "an integer", got: "a fraction")
        return ""
    }
    return n.text
}

/// 一串数字（可以带负号）的绝对值；放不进 `U64` 时是 `none`。
fn magnitude(digits: String) -> Option[U64] {
    var acc: U64 = 0
    for i in 0..digits.len() {
        const b = byte_at(s: digits, at: i)
        if b != 45 {
            const d: U64 = widen(b - 48)
            // `U64` 最大是 18446744073709551615
            if acc > 1844674407370955161 or (acc == 1844674407370955161 and d > 5) {
                return none
            }
            set acc = (acc * 10) + d
        }
    }
    return some(acc)
}

/// 整数的写法转成 `I64`；放不下时是 `none`。
fn small(digits: String) -> Option[I64] {
    const m = magnitude(digits) else {
        return none
    }
    const neg = digits.starts_with("-")
    if neg and m == 9223372036854775808 {
        return some(-9223372036854775808)
    }
    const v = narrow[I64](m) else {
        return none
    }
    if neg {
        return some(-v)
    }
    return some(v)
}

/// 最常见的整数：不超过 18 位，没有小数点和指数。别的情况什么都不读，由 `number` 处理。
fn (var c: Cursor) short() -> Option[I64] {
    const n = c.text.len()
    var i = c.at
    const neg = i < n and byte_at(s: c.text, at: i) == 45
    if neg {
        set i = i + 1
    }
    const begin = i
    var acc: I64 = 0
    var next: U8 = 0
    while i < n {
        set next = byte_at(s: c.text, at: i)
        if next < 48 or next > 57 {
            break
        }
        if i - begin == 18 {
            return none
        }
        const d: I64 = widen(next - 48)
        set acc = (acc * 10) + d
        set i = i + 1
    }
    if i == begin or (i - begin > 1 and byte_at(s: c.text, at: begin) == 48) {
        return none
    }
    if i < n and (next == 46 or next == 101 or next == 69) {
        return none
    }
    set c.at = i
    if neg {
        return some(-acc)
    }
    return some(acc)
}

/// `lo` 到 `hi`（含）之间的整数。
fn (var c: Cursor) int(lo: I64, hi: I64) -> I64 {
    c.peek()
    match c.short() {
        some(v) => {
            if v < lo or v > hi {
                c.out_of_range("\{lo}..=\{hi}")
            }
            return v
        }
        none => {}
    }
    const s = c.whole()
    if c.failed() {
        return 0
    }
    const v = small(s) else {
        c.out_of_range("\{lo}..=\{hi}")
        return 0
    }
    if v < lo or v > hi {
        c.out_of_range("\{lo}..=\{hi}")
    }
    return v
}

/// 同 `int`，用于 `U64`。
fn (var c: Cursor) uint(lo: U64, hi: U64) -> U64 {
    const s = c.whole()
    if c.failed() {
        return 0
    }
    const v = magnitude(s) else {
        c.out_of_range("\{lo}..=\{hi}")
        return 0
    }
    if v < lo or v > hi or (v > 0 and s.starts_with("-")) {
        c.out_of_range("\{lo}..=\{hi}")
    }
    return v
}

/// 小数的写法转成 `F64`；太大时是无穷。写法已经检查过。
fn real(digits: String) -> F64 {
    return txt.parse_float(digits).unwrap_or(0.0)
}

fn finite(x: F64) -> Bool {
    return x - x == 0.0
}

/// 一个数，或者 `encode` 写出来的 `"NaN"`、`"Infinity"`、`"-Infinity"`。
fn (var c: Cursor) float() -> F64 {
    const b = c.peek()
    if b == 34 {
        const s = c.str()
        if s == "NaN" {
            return txt.parse_float("nan").unwrap_or(0.0)
        }
        if s == "Infinity" {
            return txt.parse_float("inf").unwrap_or(0.0)
        }
        if s == "-Infinity" {
            return txt.parse_float("-inf").unwrap_or(0.0)
        }
        c.mismatch(want: "a number", got: "a string")
        return 0.0
    }
    if not number_next(b) {
        c.wrong("a number")
        return 0.0
    }
    const n = c.number()
    if c.failed() {
        return 0.0
    }
    const v = real(n.text)
    if not finite(v) {
        c.out_of_range("F64")
    }
    return v
}

/// 一个字符串。
fn (var c: Cursor) str() -> String {
    if c.peek() != 34 {
        c.wrong("a string")
        return ""
    }
    set c.at = c.at + 1
    const first = c.plain()
    if c.take(34) {
        return first
    }
    var parts = [first]
    while not c.take(34) {
        if c.at >= c.text.len() {
            c.syntax("the string has no closing quote")
            return ""
        }
        if not c.take(92) {
            c.syntax("write a control character in a string as \\n, \\t or \\u00XX")
            return ""
        }
        parts.push(c.escape())
        if c.failed() {
            return ""
        }
        parts.push(c.plain())
    }
    return txt.join(parts: parts, sep: "")
}

/// 字符串里不用转换的一段：到引号、反斜杠或控制字符为止。
fn (var c: Cursor) plain() -> String {
    const begin = c.at
    const n = c.text.len()
    var i = begin
    while i < n {
        const b = byte_at(s: c.text, at: i)
        if b == 34 or b == 92 or b < 32 {
            break
        }
        set i = i + 1
    }
    set c.at = i
    return cut(s: c.text, start: begin, end: i)
}

/// 反斜杠后面的部分。
fn (var c: Cursor) escape() -> String {
    if c.take(110) {
        return "\n"
    }
    if c.take(116) {
        return "\t"
    }
    if c.take(34) {
        return "\""
    }
    if c.take(92) {
        return "\\"
    }
    if c.take(47) {
        return "/"
    }
    if c.take(114) {
        return "\r"
    }
    if c.take(98) {
        return "\u{8}"
    }
    if c.take(102) {
        return "\u{c}"
    }
    if not c.take(117) {
        c.syntax("unknown escape; use \\\" \\\\ \\/ \\b \\f \\n \\r \\t \\uXXXX")
        return ""
    }
    const begin = c.at - 2
    const high = c.hex4()
    var code = high
    if high >= 0xD800 and high <= 0xDBFF {
        if not (c.take(92) and c.take(117)) {
            set c.at = begin
            c.syntax("\\uD800 to \\uDBFF must be followed by \\uDC00 to \\uDFFF")
            return ""
        }
        const low = c.hex4()
        if low < 0xDC00 or low > 0xDFFF {
            set c.at = begin
            c.syntax("\\uD800 to \\uDBFF must be followed by \\uDC00 to \\uDFFF")
            return ""
        }
        set code = 0x10000 + ((high - 0xD800) * 0x400) + (low - 0xDC00)
    }
    const ch = txt.from_code(code) else {
        set c.at = begin
        c.syntax("\\uDC00 to \\uDFFF cannot stand alone")
        return ""
    }
    return "\{ch}"
}

/// 四位十六进制数字。
fn (var c: Cursor) hex4() -> U32 {
    var v: U32 = 0
    for i in 0..4 {
        if c.at >= c.text.len() {
            c.syntax("expected four hexadecimal digits after \\u")
            return 0
        }
        const b = byte_at(s: c.text, at: c.at)
        var d: U8 = 0
        if b >= 48 and b <= 57 {
            set d = b - 48
        } else if b >= 97 and b <= 102 {
            set d = b - 87
        } else if b >= 65 and b <= 70 {
            set d = b - 55
        } else {
            c.syntax("expected four hexadecimal digits after \\u")
            return 0
        }
        const w: U32 = widen(d)
        set v = (v * 16) + w
        set c.at = c.at + 1
    }
    return v
}

/// 只有一个字符的字符串。
fn (var c: Cursor) char() -> Char {
    const s = c.str()
    if c.failed() {
        return ' '
    }
    const cs = s.chars()
    if cs.len() != 1 {
        c.mismatch(want: "a string with exactly one character", got: "\{cs.len()} characters")
        return ' '
    }
    return cs[0]
}

/// 时长：整数紧跟单位，例如 `"250ms"`。
fn (var c: Cursor) duration() -> Duration {
    const s = c.str()
    if c.failed() {
        return 0ns
    }
    var i = 0
    while i < s.len() and (
        (i == 0 and byte_at(s: s, at: 0) == 45)
        or (byte_at(s: s, at: i) >= 48 and byte_at(s: s, at: i) <= 57)
    ) {
        set i = i + 1
    }
    const unit = cut(s: s, start: i, end: s.len())
    var scale: I64 = 0
    if unit == "ns" {
        set scale = 1
    } else if unit == "us" {
        set scale = 1000
    } else if unit == "ms" {
        set scale = 1000000
    } else if unit == "s" {
        set scale = 1000000000
    } else if unit == "min" {
        set scale = 60000000000
    } else if unit == "h" {
        set scale = 3600000000000
    }
    const digits = cut(s: s, start: 0, end: i)
    if scale == 0 or i == 0 or digits == "-" {
        c.mismatch(want: "a length of time, such as 250ms", got: "a string")
        return 0ns
    }
    const limit = 9223372036854775807 / scale
    const n = small(digits) else {
        c.out_of_range("the range of a length of time")
        return 0ns
    }
    if n > limit or n < -limit {
        c.out_of_range("the range of a length of time")
        return 0ns
    }
    return time.from_ns(n * scale)
}

/// Base64 的字符串。
fn (var c: Cursor) bytes() -> Bytes {
    const s = c.str()
    var out: List[U8] = []
    if c.failed() {
        return as_bytes(out)
    }
    const n = s.len()
    var good = n % 4 == 0
    var i = 0
    while good and i < n {
        const a = sextet(byte_at(s: s, at: i))
        const b = sextet(byte_at(s: s, at: i + 1))
        const p = byte_at(s: s, at: i + 2)
        const q = byte_at(s: s, at: i + 3)
        const last = i + 4 == n
        if a == 255 or b == 255 {
            set good = false
        } else if last and p == 61 and q == 61 {
            // 一个字节：多出来的位要是 0。
            out.push((a * 4) + (b / 16))
            set good = b % 16 == 0
        } else {
            const d = sextet(p)
            const e = sextet(q)
            if d == 255 {
                set good = false
            } else if last and q == 61 {
                out.push((a * 4) + (b / 16))
                out.push(((b % 16) * 16) + (d / 4))
                set good = d % 4 == 0
            } else if e == 255 {
                set good = false
            } else {
                out.push((a * 4) + (b / 16))
                out.push(((b % 16) * 16) + (d / 4))
                out.push(((d % 4) * 64) + e)
            }
        }
        set i = i + 4
    }
    if not good {
        c.mismatch(want: "Base64 (standard alphabet, with padding)", got: "a string")
    }
    return as_bytes(out)
}

/// Base64 字符对应的 6 位数；不是 Base64 字符时是 255。
fn sextet(b: U8) -> U8 {
    if b >= 65 and b <= 90 {
        return b - 65
    }
    if b >= 97 and b <= 122 {
        return b - 71
    }
    if b >= 48 and b <= 57 {
        return b + 4
    }
    if b == 43 {
        return 62
    }
    if b == 47 {
        return 63
    }
    return 255
}

/// 进入一层：`brace` 是 `{` 或 `[`。
fn (var c: Cursor) open(brace: U8, want: String) -> Bool {
    const b = c.peek()
    if b == -1 or not c.take(brace) {
        c.wrong(want)
        return false
    }
    set c.depth = c.depth + 1
    if c.depth > 128 {
        c.syntax("nested more than 128 levels deep")
        return false
    }
    set c.fresh = true
    return true
}

/// 这一层里还有没有下一项；没有时读掉结尾的 `close`。出错时也返回 false。
fn (var c: Cursor) more(close: U8) -> Bool {
    if c.failed() {
        return false
    }
    const b = c.peek()
    const first = c.fresh
    set c.fresh = false
    if b != -1 and c.take(close) {
        set c.depth = c.depth - 1
        return false
    }
    if first and b != -1 {
        return true
    }
    if b == 44 {
        set c.at = c.at + 1
        c.peek()
        if c.at < c.text.len() and byte_at(s: c.text, at: c.at) == close {
            c.syntax("there cannot be a comma after the last item")
            return false
        }
        return true
    }
    if close == 93 {
        c.syntax("expected , or ] in the array")
    } else {
        c.syntax("expected , or } in the object")
    }
    return false
}

/// 对象的一个键，连同后面的冒号。
fn (var c: Cursor) key() -> String {
    if c.peek() != 34 {
        c.syntax("an object key must be a string in double quotes")
        return ""
    }
    const k = c.str()
    if c.failed() {
        return ""
    }
    if c.peek() != 58 {
        c.syntax("expected a colon after the key")
        return ""
    }
    set c.at = c.at + 1
    return k
}

/// 类型里没有的字段：严格时报错，否则跳过它的值。
fn (var c: Cursor) extra(key: String) {
    if c.strict {
        set c.error = some(JsonErr.unknown(path: key_step(key)))
        return
    }
    c.skip()
}

/// 跳过一个值，照样检查写法。
fn (var c: Cursor) skip() {
    const b = c.peek()
    if b == 123 {
        c.open(brace: 123, want: "")
        while c.more(125) {
            c.key()
            if not c.failed() {
                c.skip()
            }
        }
    } else if b == 91 {
        c.open(brace: 91, want: "")
        while c.more(93) {
            c.skip()
        }
    } else {
        c.scalar()
    }
}

/// 数组、对象以外的任意值。
fn (var c: Cursor) scalar() -> Value {
    const b = c.peek()
    if b == 34 {
        return Value.string(c.str())
    }
    if b == 116 or b == 102 {
        return Value.bool(c.bool())
    }
    if b == 110 {
        c.word("null")
        return Value.null
    }
    if b == -1 {
        c.syntax("the text ends here, but a value is missing")
        return Value.null
    }
    match c.short() {
        some(v) => {
            return Value.int(v)
        }
        none => {}
    }
    const n = c.number()
    if c.failed() {
        return Value.null
    }
    if n.whole {
        const i = small(n.text) else {
            return Value.big(n.text)
        }
        return Value.int(i)
    }
    const f = real(n.text)
    if finite(f) {
        return Value.float(f)
    }
    return Value.big(n.text)
}

// ------------------------------------------------------------ 写

/// `Value.big` 的内容：要是一个数，否则写出来的不是 JSON。
fn raw(digits: String) -> String {
    var c = cursor(text: digits, strict: false)
    c.number()
    if c.failed() or c.at != digits.len() {
        fail("json.Value.big must hold a number, this is \{digits}")
    }
    return digits
}

/// `Bytes` 的 Base64 写法（标准字母表，带填充）。
fn base64(b: Bytes) -> String {
    var out: List[U8] = []
    const n = b.len()
    var i = 0
    while i < n {
        const x = byte_of(b: b, at: i)
        var y: U8 = 0
        var z: U8 = 0
        if i + 1 < n {
            set y = byte_of(b: b, at: i + 1)
        }
        if i + 2 < n {
            set z = byte_of(b: b, at: i + 2)
        }
        out.push(letter(x / 4))
        out.push(letter(((x % 4) * 16) + (y / 16)))
        if i + 1 < n {
            out.push(letter(((y % 16) * 4) + (z / 64)))
        } else {
            out.push(61)
        }
        if i + 2 < n {
            out.push(letter(z % 64))
        } else {
            out.push(61)
        }
        set i = i + 3
    }
    return as_text(out)
}

/// 6 位数对应的 Base64 字符。
fn letter(n: U8) -> U8 {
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
        return 43
    }
    return 47
}

/// 把紧凑的 JSON 排成多行，缩进两格。空的数组、对象不换行。
fn indent(s: String) -> String {
    var parts: List[String] = []
    const n = s.len()
    var begin = 0
    var i = 0
    var depth = 0
    var quoted = false
    while i < n {
        const b = byte_at(s: s, at: i)
        if quoted {
            if b == 92 {
                set i = i + 1
            } else if b == 34 {
                set quoted = false
            }
        } else if b == 34 {
            set quoted = true
        } else if b == 58 {
            parts.push(cut(s: s, start: begin, end: i + 1))
            parts.push(" ")
            set begin = i + 1
        } else if b == 44 {
            parts.push(cut(s: s, start: begin, end: i + 1))
            parts.push(line_break(depth))
            set begin = i + 1
        } else if b == 123 or b == 91 {
            // 紧接着就是结尾（`}` 比 `{` 大 2，`]` 比 `[` 大 2）。
            if i + 1 < n and byte_at(s: s, at: i + 1) == b + 2 {
                set i = i + 1
            } else {
                set depth = depth + 1
                parts.push(cut(s: s, start: begin, end: i + 1))
                parts.push(line_break(depth))
                set begin = i + 1
            }
        } else if b == 125 or b == 93 {
            set depth = depth - 1
            parts.push(cut(s: s, start: begin, end: i))
            parts.push(line_break(depth))
            set begin = i
        }
        set i = i + 1
    }
    parts.push(cut(s: s, start: begin, end: n))
    return txt.join(parts: parts, sep: "")
}

fn line_break(depth: I64) -> String {
    const pad = "  "
    return "\n\{txt.repeat(s: pad, times: depth)}"
}

// ------------------------------------------------------------ 由降级直接生成，没有原生实现

/// `T` 是不是 `Option`。
native fn is_option[T]() -> Bool

/// 第 `at` 个字节。不检查范围。
native fn byte_at(s: String, at: I64) -> U8

/// 同 `byte_at`，用于 `Bytes`。
native fn byte_of(b: Bytes, at: I64) -> U8

/// 第 `start` 到 `end`（不含）个字节，和原来的字符串共用内存。不检查范围，也不检查是不是切开了字符。
native fn cut(s: String, start: I64, end: I64) -> String

/// 把一列字节当作 `Bytes`，共用内存；之后不能再改这个列表。
native fn as_bytes(b: List[U8]) -> Bytes

/// 把一列字节当作文本，规则同 `as_bytes`。内容要是合法的 UTF-8。
native fn as_text(b: List[U8]) -> String
