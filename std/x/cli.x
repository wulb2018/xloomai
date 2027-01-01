// 标准库 std.cli：命令行程序的输入输出、颜色、进度条、表格（spec/run.md 第 3 节，spec/std.md 第 38 节）。

use std.text

/// 普通命令行程序的输入输出。
pub interface Terminal @1 {
    /// 写到标准输出，不自动换行。
    fn print(s: String)
    /// 写到标准错误，不自动换行。
    fn print_error(s: String)
    /// 把字节原样写到标准输出。
    fn write(data: Bytes)
    /// 读一行，去掉行尾的换行。没有更多内容时是 none。
    fn read_line() -> Option[String]
    /// 最多读 max 个字节。空的表示结束。
    fn read(max: I64) -> Bytes
    /// 标准输出是不是终端。
    fn is_terminal() -> Bool
}

/// 文字的样子。
pub choice Style {
    /// 粗体。
    bold
    /// 暗一点。
    dim
    /// 斜体。
    italic
    /// 下划线。
    underline
    /// 红色。
    red
    /// 绿色。
    green
    /// 黄色。
    yellow
    /// 蓝色。
    blue
    /// 品红。
    magenta
    /// 青色。
    cyan
    /// 灰色。
    gray
}

/// 给文字加上样子。`on` 写 `term.is_terminal()`：不是终端时原样返回，管道和文件里就没有控制字符。
pub fn paint(s: String, style: Style, on: Bool) -> String {
    if not on or s.is_empty() {
        return s
    }
    const code = match style {
        bold => 1
        dim => 2
        italic => 3
        underline => 4
        red => 31
        green => 32
        yellow => 33
        blue => 34
        magenta => 35
        cyan => 36
        gray => 90
    }
    // 只还原自己改的，套在别的样子里面时外面的还在。
    const back = match style {
        bold => 22
        dim => 22
        italic => 23
        underline => 24
        _ => 39
    }
    return "\u{1b}[\{code}m\{s}\u{1b}[\{back}m"
}

/// 一条进度：`[=====>    ]  52%`。`width` 是方括号里面有多宽。
/// `done` 小于 0 当作 0，超过 `total` 当作全部；`total` 不是正数时算做完了。
pub fn bar(done: I64, total: I64, width: I64) -> String {
    var wide = width
    if wide < 0 {
        set wide = 0
    }
    const full = share(done: done, total: total, of: wide)
    const percent = share(done: done, total: total, of: 100)
    const filled = text.repeat(s: "=", times: full)
    var head = ""
    if full < wide {
        set head = ">"
    }
    const line = text.pad_right(s: "\{filled}\{head}", width: wide, fill: ' ')
    const number = text.pad_left(s: "\{percent}", width: 3, fill: ' ')
    return "[\{line}] \{number}%"
}

/// `of` 里面做完了的那一份，往下取整，从 0 到 `of`。
fn share(done: I64, total: I64, of: I64) -> I64 {
    if total <= 0 or done >= total {
        return of
    }
    if done <= 0 {
        return 0
    }
    var d = done
    var t = total
    // 很大的数先一起变小，乘起来才放得下。
    while t > 1_000_000_000_000 {
        set d = d / 1024
        set t = t / 1024
    }
    return (d * of) / t
}

/// 就地更新的一行进度：回到行首，写上 `label` 和进度条，擦掉后面剩下的。写到标准错误，做完以后再写一个换行。
pub fn progress(label: String, done: I64, total: I64) -> String {
    return "\r\{label} \{bar(done: done, total: total, width: 30)}\u{1b}[K"
}

/// 在终端里占几格：汉字、假名、表情占两格，附加符号不占格。
pub fn cells(s: String) -> I64 {
    var n = 0
    for c in s.chars() {
        set n = n + cell(c)
    }
    return n
}

fn cell(c: Char) -> I64 {
    return match c {
        '\u{0}'..='\u{1f}' => 0
        '\u{300}'..='\u{36f}' => 0
        '\u{200b}'..='\u{200f}' => 0
        '\u{fe00}'..='\u{fe0f}' => 0
        '\u{1100}'..='\u{115f}' => 2
        '\u{2e80}'..='\u{303e}' => 2
        '\u{3041}'..='\u{33ff}' => 2
        '\u{3400}'..='\u{4dbf}' => 2
        '\u{4e00}'..='\u{9fff}' => 2
        '\u{a000}'..='\u{a4cf}' => 2
        '\u{ac00}'..='\u{d7a3}' => 2
        '\u{f900}'..='\u{faff}' => 2
        '\u{fe30}'..='\u{fe4f}' => 2
        '\u{ff00}'..='\u{ff60}' => 2
        '\u{ffe0}'..='\u{ffe6}' => 2
        '\u{1f300}'..='\u{1f64f}' => 2
        '\u{1f680}'..='\u{1f6ff}' => 2
        '\u{1f900}'..='\u{1f9ff}' => 2
        '\u{20000}'..='\u{3fffd}' => 2
        _ => 1
    }
}

/// 一列列对齐的表格，按 `cells` 算宽度，列之间空两格，每行末尾有换行。短的行后面空着。
pub fn table(rows: List[List[String]]) -> String {
    var wide: List[I64] = []
    for r in rows {
        for c in r.enumerate() {
            const n = cells(c.value)
            if c.index == wide.len() {
                wide.push(n)
            } else if n > wide[c.index] {
                set wide[c.index] = n
            }
        }
    }
    var out: List[String] = []
    for r in rows {
        for c in r.enumerate() {
            out.push(c.value)
            // 最后一列不补空格。
            if c.index < r.len() - 1 {
                out.push(text.repeat(s: " ", times: wide[c.index] - cells(c.value) + 2))
            }
        }
        out.push("\n")
    }
    return text.join(parts: out, sep: "")
}
