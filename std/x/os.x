// 系统字符串与路径只在内存中处理。
use std.text
use std.system

/// 原始系统字符串。保留非文本数据和嵌零。
pub choice OsString {
    linux(data: Bytes)
    windows(units: List[U16])
}

/// 从 Unicode 文本产生 Windows 原始单元。
pub fn wide(value: String) -> OsString {
    var out: List[U16] = []
    for c in value.chars() {
        const n = text.code(c)
        if n < 65536 {
            out.push(narrow[U16](n).unwrap_or(0))
        } else {
            const v = n - 65536
            out.push(narrow[U16](55296 + (v / 1024)).unwrap_or(0))
            out.push(narrow[U16](56320 + (v % 1024)).unwrap_or(0))
        }
    }
    return OsString.windows(out)
}

fn decoded(units: List[U16], lossy: Bool) -> Option[String] {
    var chars: List[Char] = []
    var i = 0
    while i < units.len() {
        var n: U32 = widen(units[i])
        set i = i + 1
        if n >= 55296 and n < 56320 and i < units.len() {
            const low: U32 = widen(units[i])
            if low >= 56320 and low < 57344 {
                set n = 65536 + ((n - 55296) * 1024) + (low - 56320)
                set i = i + 1
            }
        }
        const c = text.from_code(n)
        if c.is_none() and not lossy {
            return none
        }
        chars.push(c.unwrap_or('�'))
    }
    return some(text.from_chars(chars))
}

/// 严格转换，允许嵌零。
pub fn (s: OsString) strict() -> Option[String] {
    return match s {
        linux(data) => text.decode(data)
        windows(units) => decoded(units: units, lossy: false)
    }
}

/// 仅用于展示，不可反推身份。
pub fn (s: OsString) display() -> String {
    return match s {
        linux(data) => text.decode_lossy(data)
        windows(units) => decoded(units: units, lossy: true).unwrap_or("")
    }
}

fn (s: OsString) units16() -> List[U16] {
    match s {
        windows(units) => {
            return units
        }
        linux(data) => {
            var out: List[U16] = []
            for b in data.list() {
                out.push(widen(b))
            }
            return out
        }
    }
}

/// 传入零结尾接口前检查。
pub fn (s: OsString) has_zero() -> Bool {
    for n in s.units16() {
        if n == 0 {
            return true
        }
    }
    return false
}

fn (s: OsString) is_win() -> Bool {
    return match s {
        windows(_) => true
        linux(_) => false
    }
}

/// 原始前缀类型。
pub choice Prefix {
    plain
    disk
    share
    device
    verbatim
    verbatim_disk
    verbatim_share
}

/// 根和前缀分开，保留双点。
pub record Path {
    kind: Prefix
    prefix: OsString
    rooted: Bool
    absolute: Bool
    parts: List[OsString]
}

fn disk_at(data: List[U16], at: I64) -> Bool {
    if at + 1 >= data.len() or data[at + 1] != 58 {
        return false
    }
    const c = data[at]
    return (c >= 65 and c <= 90) or (c >= 97 and c <= 122)
}

fn edge(data: List[U16], start: I64, sep: U16) -> I64 {
    var i = start
    while i < data.len() and data[i] != sep {
        set i = i + 1
    }
    return i
}

fn piece(data: List[U16], start: I64, end: I64, win: Bool) -> OsString {
    var i = start
    if win {
        var out: List[U16] = []
        while i < end {
            out.push(data[i])
            set i = i + 1
        }
        return OsString.windows(out)
    }
    var bytes: List[U8] = []
    while i < end {
        bytes.push(narrow[U8](data[i]).unwrap_or(0))
        set i = i + 1
    }
    return OsString.linux(Bytes.of(bytes))
}

/// 分量视图，不解析链接或消除双点。
pub fn (s: OsString) path() -> Path {
    const win = s.is_win()
    const raw = s.units16()
    const n = raw.len()
    const exact = win and n >= 4 and raw[0] == 92 and raw[1] == 92 and raw[2] == 63 and raw[3] == 92
    var u: List[U16] = []
    var sep: U16 = 47
    if win {
        set sep = 92
    }
    for unit in raw {
        if win and not exact and unit == 47 {
            u.push(92)
        } else {
            u.push(unit)
        }
    }
    var i = 0
    var kind = Prefix.plain
    if win and disk_at(data: u, at: 0) {
        set kind = Prefix.disk
        set i = 2
    } else if win and n >= 2 and u[0] == 92 and u[1] == 92 {
        var server = 2
        if exact {
            if n >= 8 and u[4] == 85 and u[5] == 78 and u[6] == 67 and u[7] == 92 {
                set server = 8
            } else if disk_at(data: u, at: 4) {
                set kind = Prefix.verbatim_disk
                set i = 6
            } else {
                set kind = Prefix.verbatim
                set i = edge(data: u, start: 4, sep: sep)
            }
        } else if n >= 4 and u[2] == 46 and u[3] == 92 {
            set kind = Prefix.device
            set i = edge(data: u, start: 4, sep: sep)
        }
        if i == 0 {
            const a = edge(data: u, start: server, sep: sep)
            if a > server and a < n {
                const b = edge(data: u, start: a + 1, sep: sep)
                if b > a + 1 {
                    set i = b
                    set kind = Prefix.share
                    if exact {
                        set kind = Prefix.verbatim_share
                    }
                }
            }
        }
    }
    const prefix = piece(data: raw, start: 0, end: i, win: win)
    const implicit = kind != Prefix.plain and kind != Prefix.disk and kind != Prefix.verbatim_disk
    const root = implicit or (i < n and u[i] == sep)
    var parts: List[OsString] = []
    while i < n {
        if u[i] == sep {
            set i = i + 1
            continue
        }
        const end = edge(data: u, start: i, sep: sep)
        if exact or end != i + 1 or u[i] != 46 or (parts.is_empty() and not root) {
            parts.push(piece(data: raw, start: i, end: end, win: win))
        }
        set i = end
    }
    return Path {
        kind: kind,
        prefix: prefix,
        rooted: root,
        absolute: root and (not win or kind != Prefix.plain),
        parts: parts,
    }
}

/// 按完整分量去掉基准。成功的空列表与失败分开。
pub fn (target: OsString) strip_prefix(base: OsString) -> Option[List[OsString]] {
    const t = target.path()
    const b = base.path()
    if b.kind != t.kind or b.prefix != t.prefix or b.rooted != t.rooted or b.parts.len() > t.parts.len() {
        return none
    }
    var i = 0
    var out: List[OsString] = []
    for part in t.parts {
        if i < b.parts.len() {
            if part != b.parts[i] {
                return none
            }
        } else {
            out.push(part)
        }
        set i = i + 1
    }
    return some(out)
}

/// 授权环境项，none 表示确认缺失。
pub record Variable {
    name: OsString
    value: Option[OsString]
}

/// 同一启动快照的参数、工作目录与请求的变量。
pub record Snapshot {
    args: List[OsString]
    variables: List[Variable]
    cwd: OsString
}

/// 环境信息只通过已授权的提供方读取。
pub interface Environment @1 {
    fn snapshot(names: List[OsString]) -> Result[Snapshot, system.SystemErr]
    fn directory(name: String) -> Result[OsString, system.SystemErr]
    fn version() -> Result[String, system.SystemErr]
}

/// 从同一根的基准目录到目标的相对分量。拒绝无法静态倒退的双点基准。
pub fn (target: OsString) relative_to(base: OsString) -> Option[List[OsString]] {
    const t = target.path()
    const b = base.path()
    if b.kind != t.kind or b.prefix != t.prefix or b.rooted != t.rooted {
        return none
    }
    if t.kind != Prefix.plain and t.kind != Prefix.disk and t.kind != Prefix.share {
        return none
    }
    var up = OsString.linux("..".bytes())
    var dot = OsString.linux(".".bytes())
    if target.is_win() {
        set up = wide("..")
        set dot = wide(".")
    }
    var i = 0
    var j = 0
    if b.parts.get(0) == some(dot) {
        set i = 1
    }
    if t.parts.get(0) == some(dot) {
        set j = 1
    }
    while i < b.parts.len() and j < t.parts.len() and b.parts[i] == t.parts[j] {
        set i = i + 1
        set j = j + 1
    }
    var out: List[OsString] = []
    while i < b.parts.len() {
        if b.parts[i] == up {
            return none
        }
        out.push(up)
        set i = i + 1
    }
    while j < t.parts.len() {
        out.push(t.parts[j])
        set j = j + 1
    }
    return some(out)
}
