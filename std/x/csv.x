// 标准库 std.csv：逗号分隔的表格（spec/std.md 第 16 节），规则是 RFC 4180。

use std.text

/// 读不出。行号从 1 数，引号里的换行也算。
pub choice CsvErr {
    /// 写法不对：引号没有结束，或者结束以后还有别的字。
    syntax(line: I64, reason: String)
    /// 这一行的列数和表头不一样。
    columns(line: I64, want: I64, got: I64)
    /// 表头里有两列同名。
    same_name(name: String)
}

/// 读成一行一行的文字。空行跳过；最后一行的换行可以没有；开头的 BOM 去掉。
pub fn parse(s: String) -> Result[List[List[String]], CsvErr] {
    var out: List[List[String]] = []
    for r in read(s)? {
        out.push(r.cells)
    }
    return ok(out)
}

/// 第一行是表头，后面每行读成一个 `Map`：列名 → 文字，顺序和表头一样。每行的列数要和表头一样。
pub fn parse_table(s: String) -> Result[List[Map[String, String]], CsvErr] {
    const all = read(s)?
    var out: List[Map[String, String]] = []
    if all.is_empty() {
        return ok(out)
    }
    const names = all[0].cells
    var seen: Map[String, Bool] = Map.new()
    for name in names {
        if seen.contains(name) {
            return err(CsvErr.same_name(name))
        }
        seen.insert(key: name, value: true)
    }
    for i in 1..all.len() {
        const r = all[i]
        if r.cells.len() != names.len() {
            return err(CsvErr.columns(line: r.line, want: names.len(), got: r.cells.len()))
        }
        var m: Map[String, String] = Map.new()
        for k in 0..names.len() {
            m.insert(key: names[k], value: r.cells[k])
        }
        out.push(m)
    }
    return ok(out)
}

/// 写成 CSV，每行末尾是 `\n`。有逗号、引号、换行的文字自动加引号。
pub fn write(rows: List[List[String]]) -> String {
    var out: List[String] = []
    for r in rows {
        if r.len() == 1 and r[0].is_empty() {
            // 不加引号就成了空行，读的时候会跳过。
            out.push("\"\"\n")
        } else {
            out.push(text.join(parts: r.map(|c| quoted(c)), sep: ","))
            out.push("\n")
        }
    }
    return text.join(parts: out, sep: "")
}

/// 写出表头 `columns` 和每一行。行里没有的列写成空的，多出来的键不写。
pub fn write_table(columns: List[String], rows: List[Map[String, String]]) -> String {
    var out = [columns]
    for r in rows {
        out.push(columns.map(|c| r.get(c).unwrap_or("")))
    }
    return write(out)
}

/// 一行和它开始的行号。
record Row {
    line: I64
    cells: List[String]
}

fn quoted(s: String) -> String {
    if s.contains(",") or s.contains("\"") or s.contains("\n") or s.contains("\r") {
        const body = text.replace(s: s, old: "\"", new: "\"\"")
        return "\"\{body}\""
    }
    return s
}

/// 切成一行一行、一格一格。
fn read(s: String) -> Result[List[Row], CsvErr] {
    var out: List[Row] = []
    var cells: List[String] = []
    const all = s.bytes()
    const bytes = all.list()
    const n = bytes.len()
    var i = 0
    if s.starts_with("\u{FEFF}") {
        set i = 3
    }
    var line = 1
    // 这一行从哪里开始，在第几行。
    var start = i
    var first = 1
    while i < n {
        // 读一格。
        const begin = i
        if bytes[i] == 34 {
            var parts: List[String] = []
            const opened = line
            var piece = i + 1
            var open = true
            set i = i + 1
            while open {
                if i >= n {
                    return err(CsvErr.syntax(line: opened, reason: "the quotes never end"))
                }
                const b = bytes[i]
                if b == 34 {
                    parts.push(text.decode_lossy(all.slice(start: piece, end: i)))
                    if i + 1 < n and bytes[i + 1] == 34 {
                        // 两个引号是一个引号字符，从第二个接着读。
                        set piece = i + 1
                        set i = i + 2
                    } else {
                        set i = i + 1
                        set open = false
                    }
                } else {
                    if b == 10 or (b == 13 and bytes.get(i + 1) != some(10)) {
                        set line = line + 1
                    }
                    set i = i + 1
                }
            }
            if i < n and not ends_cell(bytes[i]) {
                return err(
                    CsvErr.syntax(line: line, reason: "there is more text after the closing quote"),
                )
            }
            cells.push(text.join(parts: parts, sep: ""))
        } else {
            while i < n and not ends_cell(bytes[i]) {
                set i = i + 1
            }
            cells.push(text.decode_lossy(all.slice(start: begin, end: i)))
        }
        // 这一格后面是什么。
        if i < n and bytes[i] == 44 {
            set i = i + 1
            if i == n {
                // 最后一个字符是逗号，后面还有一个空的格。
                cells.push("")
            } else {
                continue
            }
        }
        if i > start {
            out.push(Row { line: first, cells: cells })
        }
        set cells = []
        if i < n and bytes[i] == 13 and bytes.get(i + 1) == some(10) {
            set i = i + 1
        }
        set i = i + 1
        set line = line + 1
        set start = i
        set first = line
    }
    return ok(out)
}

/// 逗号或换行。
fn ends_cell(b: U8) -> Bool {
    return b == 44 or b == 10 or b == 13
}
