// 标准库 std.date：日期、星期、时区（spec/std.md 第 12 节）。时刻和时长在 std.time。

use std.text as txt
use std.time

/// 时区。
pub choice Zone {
    /// 这台电脑的时区，夏令时也算进去。测试里固定是 UTC，每次运行结果一样。
    local
    /// 协调世界时。
    utc
    /// 比 UTC 早多少分钟：北京时间是 `fixed(minutes: 480)`，在 UTC 以西的是负数。
    fixed(minutes: I64 in -1439..=1439)
}

/// 年月日和时分秒，不带时区。
///
/// `of`、`parse` 只给出真有的日子。自己写出的 2 月 30 日这样的日子，按 2 月 1 日往后数 29 天来算。
pub record DateTime {
    /// 公元几年。
    year: I64
    /// 月，1 到 12。
    month: I64 in 1..=12
    /// 日，从 1 数起。
    day: I64 in 1..=31
    /// 时，0 到 23。
    hour: I64 in 0..=23
    /// 分。
    minute: I64 in 0..=59
    /// 秒。
    second: I64 in 0..=59
    /// 不满一秒的部分，纳秒。
    ns: I64 in 0..=999_999_999
}

/// 读不出日期的原因。
pub choice DateErr {
    /// 写法不对。`column` 是第几个字符，从 1 数起。
    syntax(column: I64, reason: String)
    /// 写法对，但是没有这一天或者这个时刻，例如 2 月 30 日、25 点。
    not_real
    /// 超出了 `time.Instant` 的范围：大约是 1677 年到 2262 年。
    out_of_range
}

/// 这一天的 0 点。没有这一天时是 `none`。
pub fn of(year: I64, month: I64, day: I64) -> Option[DateTime] {
    if month < 1 or month > 12 or day < 1 {
        return none
    }
    if day > days_in_month(year: year, month: month) {
        return none
    }
    return some(
        DateTime { year: year, month: month, day: day, hour: 0, minute: 0, second: 0, ns: 0 },
    )
}

/// 现在是几月几日几点。
pub fn now(zone: Zone) -> DateTime {
    return from_instant(t: time.now(), zone: zone)
}

/// 一个时刻在 `zone` 是几月几日几点。
pub fn from_instant(t: time.Instant, zone: Zone) -> DateTime {
    const seconds = down(a: t.unix_ns, b: 1_000_000_000)
    const here = seconds + offset(zone: zone, seconds: seconds)
    return build(
        days: down(a: here, b: 86_400),
        seconds: left(a: here, b: 86_400),
        ns: left(a: t.unix_ns, b: 1_000_000_000),
    )
}

/// 这一年这个月有几天。
pub fn days_in_month(year: I64, month: I64 in 1..=12) -> I64 {
    if month == 2 {
        if year % 4 == 0 and (year % 100 != 0 or year % 400 == 0) {
            return 29
        }
        return 28
    }
    if month == 4 or month == 6 or month == 9 or month == 11 {
        return 30
    }
    return 31
}

/// 同一天的另一个时刻，不满一秒的部分是 0。没有这个时刻时是 `none`。
pub fn (d: DateTime) at(hour: I64, minute: I64, second: I64) -> Option[DateTime] {
    if hour < 0 or hour > 23 or minute < 0 or minute > 59 or second < 0 or second > 59 {
        return none
    }
    return some(
        DateTime {
            year: d.year,
            month: d.month,
            day: d.day,
            hour: hour,
            minute: minute,
            second: second,
            ns: 0,
        },
    )
}

/// 在 `zone` 的这个日期和时间是哪个时刻。超出 `time.Instant` 的范围（大约 1677 年到 2262 年）时是 `none`。
///
/// 夏令时开始时跳过去的那一段，往后推一样长；结束时重复的那一段，取前一次。
pub fn (d: DateTime) to_instant(zone: Zone) -> Option[time.Instant] {
    if d.year < 1600 or d.year > 2300 {
        return none
    }
    const here = (d.days() * 86_400) + d.seconds()
    var s = here - offset(zone: zone, seconds: here - 86_400)
    if offset(zone: zone, seconds: s) != here - s {
        // 离上一天换过夏令时。换过以后的算法也不对，说明这个时刻被跳过去了。
        const later = here - offset(zone: zone, seconds: here + 86_400)
        if offset(zone: zone, seconds: later) == here - later {
            set s = later
        }
    }
    if s > 9_223_372_036 or (s == 9_223_372_036 and d.ns > 854_775_807) {
        return none
    }
    if s < -9_223_372_037 or (s == -9_223_372_037 and d.ns < 145_224_192) {
        return none
    }
    if s < 0 {
        // 先加一秒再减，最小的几个时刻也不溢出。
        return some(time.Instant { unix_ns: ((s + 1) * 1_000_000_000) + (d.ns - 1_000_000_000) })
    }
    return some(time.Instant { unix_ns: (s * 1_000_000_000) + d.ns })
}

/// 星期几：1 是星期一，7 是星期日。
pub fn (d: DateTime) weekday() -> I64 {
    return left(a: d.days() + 3, b: 7) + 1
}

/// 往后数 `days` 天，时分秒不变。负数是往前。
pub fn (d: DateTime) add_days(days: I64) -> DateTime {
    return build(days: d.days() + days, seconds: d.seconds(), ns: d.ns)
}

/// 往后数 `months` 个月，时分秒不变。负数是往前。那个月没有这一天时取最后一天：1 月 31 日加一个月是 2 月 28 日或 29 日。
pub fn (d: DateTime) add_months(months: I64) -> DateTime {
    const total = (d.year * 12) + (d.month - 1) + months
    const year = down(a: total, b: 12)
    const month = left(a: total, b: 12) + 1
    var day = days_in_month(year: year, month: month)
    if d.day < day {
        set day = d.day
    }
    return DateTime {
        year: year,
        month: month,
        day: day,
        hour: d.hour,
        minute: d.minute,
        second: d.second,
        ns: d.ns,
    }
}

/// 过了 `by` 以后的日期和时间，不管夏令时。往前算写成 `d.add(0s - 90min)`。
pub fn (d: DateTime) add(by: Duration) -> DateTime {
    const day_ns = 86_400_000_000_000
    const n = time.to_ns(by)
    const total = (n % day_ns) + (d.seconds() * 1_000_000_000) + d.ns
    const rest = left(a: total, b: day_ns)
    return build(
        days: d.days() + (n / day_ns) + down(a: total, b: day_ns),
        seconds: rest / 1_000_000_000,
        ns: rest % 1_000_000_000,
    )
}

/// 到 `other` 那天还有几天，只看日期，不看时分秒。`other` 更早时是负数。
pub fn (d: DateTime) days_until(other: DateTime) -> I64 {
    return other.days() - d.days()
}

/// 是不是比 `other` 早。
pub fn (d: DateTime) is_before(other: DateTime) -> Bool {
    if d.days() != other.days() {
        return d.days() < other.days()
    }
    if d.seconds() != other.seconds() {
        return d.seconds() < other.seconds()
    }
    return d.ns < other.ns
}

/// 按 `pattern` 写出：`YYYY-MM-DD` 是 `2026-12-23`，`M月D日 HH:mm` 是 `12月23日 09:05`。
///
/// `YYYY` 四位的年，`YY` 年的后两位；`MM`、`DD`、`HH`、`mm`、`ss` 是两位的月、日、时、分、秒，只写一个字母时不补零；`SSS` 是毫秒。
/// `T` 和标点、汉字原样写出，别的英文字母要放在方括号里：`[at] HH:mm`。写了看不懂的字母是程序的 bug，这根线断线。
pub fn (d: DateTime) format(pattern: String) -> String {
    var parts: List[String] = []
    for p in pieces(pattern) {
        if p.is_field {
            parts.push(d.field(p.body))
        } else {
            parts.push(p.body)
        }
    }
    return txt.join(parts: parts, sep: "")
}

/// 读日期：`2026-12-23`、`2026-12-23 09:05`、`2026-12-23T09:05:30.25`，没有写的时分秒是 0。前后不能有空格。
/// 后面带着时区（`Z`、`+08:00`）的用 `parse_instant`，别的写法用 `parse_as`。
pub fn parse(s: String) -> Result[DateTime, DateErr] {
    var c = Cursor { chars: s.chars(), at: 0 }
    const d = c.date_time()?
    if c.sees_zone() {
        return err(c.wrong("a time zone follows; use parse_instant to read it"))
    }
    c.finish()?
    return ok(d)
}

/// 按 `pattern` 读日期，写法和 `format` 一样：`parse_as(s: "2026/1/5", pattern: "YYYY/M/D")`。
/// 两个字母的正好读两位数字，一个字母的读一位或两位。`YY` 是 2000 年以后。没有写到的部分：年是 2000，月、日是 1，时分秒是 0。
pub fn parse_as(s: String, pattern: String) -> Result[DateTime, DateErr] {
    var c = Cursor { chars: s.chars(), at: 0 }
    var got: Map[String, I64] = Map.new()
    for p in pieces(pattern) {
        if not p.is_field {
            c.exact(p.body)?
            continue
        }
        const most = match p.body.len() {
            1 => 2
            _ => p.body.len()
        }
        const n = c.digits(least: p.body.len(), most: most)?
        if p.body == "YY" {
            got.insert(key: "Y", value: 2000 + n)
        } else {
            got.insert(key: "\{p.body.chars()[0]}", value: n)
        }
    }
    c.finish()?
    return real(
        year: got.get("Y").unwrap_or(2000),
        month: got.get("M").unwrap_or(1),
        day: got.get("D").unwrap_or(1),
        hour: got.get("H").unwrap_or(0),
        minute: got.get("m").unwrap_or(0),
        second: got.get("s").unwrap_or(0),
        ns: got.get("S").unwrap_or(0) * 1_000_000,
    )
}

/// 读一个时刻，用 ISO 8601 的写法：`2026-12-23T01:05:00Z`、`2026-12-23T09:05:00+08:00`。没有写时区的，按 `zone` 算。
pub fn parse_instant(s: String, zone: Zone) -> Result[time.Instant, DateErr] {
    var c = Cursor { chars: s.chars(), at: 0 }
    const d = c.date_time()?
    var place = zone
    if c.sees_zone() {
        set place = c.zone()?
    }
    c.finish()?
    const t = d.to_instant(place) else {
        return err(DateErr.out_of_range)
    }
    return ok(t)
}

/// 按 ISO 8601 写出一个时刻，带上时区：`2026-12-23T09:05:00+08:00`，UTC 写成 `Z`。有不满一秒的部分时写 3、6 或 9 位小数。
pub fn iso(t: time.Instant, zone: Zone) -> String {
    const minutes = offset(zone: zone, seconds: down(a: t.unix_ns, b: 1_000_000_000)) / 60
    const d = from_instant(t: t, zone: Zone.fixed(minutes: minutes))
    var parts = [d.format("YYYY-MM-DDTHH:mm:ss")]
    if d.ns != 0 {
        const nine = padded(n: d.ns, width: 9)
        if d.ns % 1_000_000 == 0 {
            parts.push(".\{txt.slice(s: nine, start: 0, end: 3)}")
        } else if d.ns % 1000 == 0 {
            parts.push(".\{txt.slice(s: nine, start: 0, end: 6)}")
        } else {
            parts.push(".\{nine}")
        }
    }
    if zone == Zone.utc {
        parts.push("Z")
    } else if minutes < 0 {
        parts.push("-\{padded(n: -minutes / 60, width: 2)}:\{padded(n: -minutes % 60, width: 2)}")
    } else {
        parts.push("+\{padded(n: minutes / 60, width: 2)}:\{padded(n: minutes % 60, width: 2)}")
    }
    return txt.join(parts: parts, sep: "")
}

/// 从 1970-01-01 起的第几天。
fn (d: DateTime) days() -> I64 {
    // 一年从 3 月算起，2 月 29 日就排在最后，不影响别的月。400 年一个周期，正好 146097 天。
    var y = d.year
    if d.month <= 2 {
        set y = y - 1
    }
    const era = down(a: y, b: 400)
    const n = left(a: y, b: 400)
    const before = (((153 * ((d.month + 9) % 12)) + 2) / 5) + (d.day - 1)
    return (era * 146_097) + (n * 365) + (n / 4) - (n / 100) + before - 719_468
}

/// 这一天过了多少秒。
fn (d: DateTime) seconds() -> I64 {
    return (d.hour * 3600) + (d.minute * 60) + d.second
}

/// 从 1970-01-01 起的第几天、那天过了多少秒 → 日期和时间。
fn build(days: I64, seconds: I64, ns: I64) -> DateTime {
    const z = days + 719_468
    const era = down(a: z, b: 146_097)
    const n = left(a: z, b: 146_097)
    const years = (n - (n / 1460) + (n / 36_524) - (n / 146_096)) / 365
    const rest = n - ((years * 365) + (years / 4) - (years / 100))
    const m = ((5 * rest) + 2) / 153
    var year = (era * 400) + years
    var month = m + 3
    if m >= 10 {
        set month = m - 9
        set year = year + 1
    }
    return DateTime {
        year: year,
        month: month,
        day: rest - (((153 * m) + 2) / 5) + 1,
        hour: seconds / 3600,
        minute: seconds / 60 % 60,
        second: seconds % 60,
        ns: ns,
    }
}

/// 各个数都对得上真有的日子和时刻时，拼成日期。
fn real(
    year: I64,
    month: I64,
    day: I64,
    hour: I64,
    minute: I64,
    second: I64,
    ns: I64,
) -> Result[DateTime, DateErr] {
    const d = of(year: year, month: month, day: day) else {
        return err(DateErr.not_real)
    }
    const t = d.at(hour: hour, minute: minute, second: second) else {
        return err(DateErr.not_real)
    }
    return ok(
        DateTime {
            year: t.year,
            month: t.month,
            day: t.day,
            hour: t.hour,
            minute: t.minute,
            second: t.second,
            ns: ns,
        },
    )
}

/// `zone` 在从 1970-01-01 00:00:00 UTC 起第 `seconds` 秒时，比 UTC 早多少秒。
fn offset(zone: Zone, seconds: I64) -> I64 {
    return match zone {
        local => offset_at(seconds)
        utc => 0
        fixed(minutes) => minutes * 60
    }
}

/// 本机的时区那时比 UTC 早多少秒。
native fn offset_at(seconds: I64) -> I64

/// 往小取整的除法，`b` 是正数。
fn down(a: I64, b: I64) -> I64 {
    if a % b < 0 {
        return (a / b) - 1
    }
    return a / b
}

/// `down` 剩下的余数，不会是负的。
fn left(a: I64, b: I64) -> I64 {
    const n = a % b
    if n < 0 {
        return n + b
    }
    return n
}

/// 补零到 `width` 位。
fn padded(n: I64, width: I64) -> String {
    if n < 0 {
        const rest = txt.pad_left(s: "\{-n}", width: width, fill: '0')
        return "-\{rest}"
    }
    return txt.pad_left(s: "\{n}", width: width, fill: '0')
}

/// 格式里的一段。
record Piece {
    body: String
    /// 要换成数字的字母，还是原样的文字。
    is_field: Bool
}

/// 把格式切成一段一段。
fn pieces(pattern: String) -> List[Piece] {
    const chars = pattern.chars()
    var out: List[Piece] = []
    var i = 0
    while i < chars.len() {
        const c = chars[i]
        const begin = i
        set i = i + 1
        if c == '[' {
            while i < chars.len() and chars[i] != ']' {
                set i = i + 1
            }
            if i == chars.len() {
                fail("std.date: the square bracket in the format `\{pattern}` never ends")
            }
            out.push(
                Piece { body: txt.slice(s: pattern, start: begin + 1, end: i), is_field: false },
            )
            set i = i + 1
            continue
        }
        const letter = (c >= 'a' and c <= 'z') or (c >= 'A' and c <= 'Z')
        if not letter or c == 'T' {
            out.push(Piece { body: "\{c}", is_field: false })
            continue
        }
        while i < chars.len() and chars[i] == c {
            set i = i + 1
        }
        const body = txt.slice(s: pattern, start: begin, end: i)
        if not " YYYY YY MM M DD D HH H mm m ss s SSS ".contains(" \{body} ") {
            fail(
                "std.date: unknown `\{body}` in the format `\{pattern}`; use YYYY YY MM M DD D HH H mm m ss s SSS, and put other letters in square brackets",
            )
        }
        out.push(Piece { body: body, is_field: true })
    }
    return out
}

/// 格式里的字母换成数字。
fn (d: DateTime) field(name: String) -> String {
    const width = name.len()
    return match name.chars()[0] {
        'Y' => match width {
            2 => padded(n: left(a: d.year, b: 100), width: 2)
            _ => padded(n: d.year, width: 4)
        }
        'M' => padded(n: d.month, width: width)
        'D' => padded(n: d.day, width: width)
        'H' => padded(n: d.hour, width: width)
        'm' => padded(n: d.minute, width: width)
        's' => padded(n: d.second, width: width)
        _ => padded(n: d.ns / 1_000_000, width: 3)
    }
}

/// 从左到右读一串字符。
record Cursor {
    chars: List[Char]
    /// 读到第几个，从 0 数起。
    at: I64
}

/// 在这里出的错。
fn (c: Cursor) wrong(reason: String) -> DateErr {
    return DateErr.syntax(column: c.at + 1, reason: reason)
}

/// 下一个字符是不是 `want`；是就读掉。
fn (var c: Cursor) take(want: Char) -> Bool {
    if c.chars.get(c.at) != some(want) {
        return false
    }
    set c.at = c.at + 1
    return true
}

/// 读掉和 `body` 一样的文字。
fn (var c: Cursor) exact(body: String) -> Result[Unit, DateErr] {
    for want in body.chars() {
        if not c.take(want) {
            return err(c.wrong("expected `\{want}`"))
        }
    }
    return ok(())
}

/// 读至少 `least` 位、最多 `most` 位数字。
fn (var c: Cursor) digits(least: I64, most: I64) -> Result[I64, DateErr] {
    var n = 0
    var count = 0
    while count < most {
        const next = c.chars.get(c.at) else {
            break
        }
        if next < '0' or next > '9' {
            break
        }
        const digit: I64 = widen(txt.code(next) - 48)
        set n = (n * 10) + digit
        set count = count + 1
        set c.at = c.at + 1
    }
    if count < least {
        return err(c.wrong("expected a number of \{least} digits"))
    }
    return ok(n)
}

/// 后面没有别的了。
fn (c: Cursor) finish() -> Result[Unit, DateErr] {
    if c.at < c.chars.len() {
        return err(c.wrong("there is extra text at the end"))
    }
    return ok(())
}

/// 读 `2026-12-23`，后面可以有 `T` 或空格加时分秒。
fn (var c: Cursor) date_time() -> Result[DateTime, DateErr] {
    const year = c.digits(least: 4, most: 4)?
    c.exact("-")?
    const month = c.digits(least: 2, most: 2)?
    c.exact("-")?
    const day = c.digits(least: 2, most: 2)?
    if not c.take('T') and not c.take(' ') and not c.take('t') {
        return real(year: year, month: month, day: day, hour: 0, minute: 0, second: 0, ns: 0)
    }
    const hour = c.digits(least: 2, most: 2)?
    c.exact(":")?
    const minute = c.digits(least: 2, most: 2)?
    var second = 0
    var ns = 0
    if c.take(':') {
        set second = c.digits(least: 2, most: 2)?
        if c.take('.') or c.take(',') {
            const begin = c.at
            set ns = c.digits(least: 1, most: 9)?
            for i in (c.at - begin)..9 {
                set ns = ns * 10
            }
            // 比纳秒更细的部分忽略。
            while c.digits(least: 1, most: 9).is_ok() {}
        }
    }
    return real(
        year: year,
        month: month,
        day: day,
        hour: hour,
        minute: minute,
        second: second,
        ns: ns,
    )
}

/// 后面是不是时区。
fn (c: Cursor) sees_zone() -> Bool {
    const next = c.chars.get(c.at) else {
        return false
    }
    return next == 'Z' or next == 'z' or next == '+' or next == '-'
}

/// 读时区：`Z`、`+08:00`、`+0800`、`+08`。
fn (var c: Cursor) zone() -> Result[Zone, DateErr] {
    if c.take('Z') or c.take('z') {
        return ok(Zone.utc)
    }
    const west = c.take('-')
    if not west {
        c.exact("+")?
    }
    const hours = c.digits(least: 2, most: 2)?
    var minutes = 0
    if c.take(':') or c.at < c.chars.len() {
        set minutes = c.digits(least: 2, most: 2)?
    }
    if hours > 23 or minutes > 59 {
        return err(DateErr.not_real)
    }
    if west {
        return ok(Zone.fixed(minutes: -((hours * 60) + minutes)))
    }
    return ok(Zone.fixed(minutes: (hours * 60) + minutes))
}

/// 变更时刻起开始使用新的 UTC 分钟偏移。
pub record Transition {
    at: time.Instant
    minutes: I64
}

/// 具名时区的一段规则。覆盖 [start, end)，由调用方提供版本和数据。
pub record ZoneTable {
    name: String
    version: String
    start: time.Instant
    end: time.Instant
    initial: I64
    changes: List[Transition]
}

/// 局部日历时间的可能解释。重复时保留两个候选，按实际时间排序。
pub choice Resolution {
    unique(at: time.Instant)
    skipped
    repeated(first: time.Instant, second: time.Instant)
}

/// 不把规则缺失、范围不足或无效日期误报为夏令时跳时。
pub choice ZoneErr {
    invalid_rules
    invalid_date
    outside
}

fn (z: ZoneTable) validate() -> Result[Unit, ZoneErr] {
    if z.name == "" or z.version == "" or z.start.unix_ns >= z.end.unix_ns {
        return err(ZoneErr.invalid_rules)
    }
    if z.initial < -1439 or z.initial > 1439 {
        return err(ZoneErr.invalid_rules)
    }
    var last = z.start.unix_ns
    for change in z.changes {
        if change.at.unix_ns <= last or change.at.unix_ns >= z.end.unix_ns {
            return err(ZoneErr.invalid_rules)
        }
        if change.minutes < -1439 or change.minutes > 1439 {
            return err(ZoneErr.invalid_rules)
        }
        set last = change.at.unix_ns
    }
    return ok(())
}

/// 在表的有效期内查询 UTC 偏移，单位为分钟。
pub fn (z: ZoneTable) offset_at(t: time.Instant) -> Result[I64, ZoneErr] {
    z.validate()?
    if t.unix_ns < z.start.unix_ns or t.unix_ns >= z.end.unix_ns {
        return err(ZoneErr.outside)
    }
    var offset_minutes = z.initial
    for change in z.changes {
        if t.unix_ns < change.at.unix_ns {
            break
        }
        set offset_minutes = change.minutes
    }
    return ok(offset_minutes)
}

/// 枚举落在各偏移有效区间内的候选。要求所有合法分钟偏移的候选都在表内。
pub fn (z: ZoneTable) resolve(local: DateTime) -> Result[Resolution, ZoneErr] {
    z.validate()?
    if local.year < 1600 or local.year > 2300 {
        return err(ZoneErr.outside)
    }
    if local.day > days_in_month(year: local.year, month: local.month) {
        return err(ZoneErr.invalid_date)
    }
    const earliest = local.to_instant(Zone.fixed(1439)) else {
        return err(ZoneErr.outside)
    }
    const latest = local.to_instant(Zone.fixed(-1439)) else {
        return err(ZoneErr.outside)
    }
    if earliest.unix_ns < z.start.unix_ns or latest.unix_ns >= z.end.unix_ns {
        return err(ZoneErr.outside)
    }
    var begin = z.start.unix_ns
    var minutes = z.initial
    var hits: List[time.Instant] = []
    const total = z.changes.len()
    for i in 0..=total {
        var stop = z.end.unix_ns
        if i < total {
            set stop = z.changes[i].at.unix_ns
        }
        const candidate = local.to_instant(Zone.fixed(minutes)) else {
            return err(ZoneErr.outside)
        }
        if candidate.unix_ns >= begin and candidate.unix_ns < stop {
            hits.push(candidate)
        }
        if i < total {
            set begin = stop
            set minutes = z.changes[i].minutes
        }
    }
    if hits.len() == 0 {
        return ok(Resolution.skipped)
    }
    if hits.len() == 1 {
        return ok(Resolution.unique(hits[0]))
    }
    if hits.len() == 2 {
        return ok(Resolution.repeated(first: hits[0], second: hits[1]))
    }
    return err(ZoneErr.invalid_rules)
}
