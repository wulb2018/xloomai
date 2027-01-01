use std.args
use std.cli
use std.text

/// 从标准输入里挑出有这段文字的行，或者统计它们。
///
/// 退出码：0 挑到了，1 一行也没有挑到，2 参数写错了。
strand Main @1 {
    need term: cli.Terminal@1

    /// 程序从这里开始。
    /// argv: 命令行参数
    tool main(argv: List[String]) -> I64 {
        const p = command().parse(argv) else |stop| {
            if stop.code == 0 {
                term.print(stop.message)
            } else {
                term.print_error(stop.message)
            }
            return stop.code
        }
        const limit = p.number("limit").unwrap_or(0)
        if limit < 0 {
            term.print_error("pick: --limit must not be negative\n")
            return 2
        }

        const word = fold(s: p.get("text").unwrap_or(""), ignore_case: p.has("ignore-case"))
        const mark = term.is_terminal() and not p.has("invert") and not p.has("ignore-case")
        const show = not p.has("count") and not p.has("stats")
        var total = tally()
        var at = 0
        while limit == 0 or total.lines < limit {
            const line = term.read_line() else {
                break
            }
            set at = at + 1
            const found = fold(s: line, ignore_case: p.has("ignore-case")).contains(word)
            if found == p.has("invert") {
                continue
            }
            total.add(line: line, full: p.has("stats"))
            if show {
                const number = match p.has("number") {
                    true => "\{at}:"
                    false => ""
                }
                term.print("\{number}\{painted(line: line, word: word, on: mark)}\n")
            }
        }

        if p.has("count") {
            term.print("\{total.lines}\n")
        }
        if p.has("stats") {
            term.print(total.report())
        }
        return match total.lines {
            0 => 1
            _ => 0
        }
    }
}

/// 认得哪些参数。帮助由它自动写。
fn command() -> args.Command {
    return args.command(
        name: "pick",
        about: "Prints the lines of standard input that contain a text.",
        args: [
            args.input(name: "text", about: "The text to look for.").required(),
            args.flag(
                name: "ignore-case",
                about: "Treat upper and lower case as the same.",
            ).short('i'),
            args.flag(name: "invert", about: "Pick the lines without the text.").short('v'),
            args.flag(name: "number", about: "Show line numbers.").short('n'),
            args.flag(name: "count", about: "Print only how many lines were picked.").short('c'),
            args.flag(
                name: "stats",
                about: "Print only lines, words, characters and the longest line.",
            ).short('s'),
            args.number(
                name: "limit",
                about: "Stop after this many lines. 0 means no limit.",
            ).default("0"),
        ],
    ).version("1.0.0")
}

/// 比较以前的写法：看上去一样的字写成同一种，要的话不分大小写。
fn fold(s: String, ignore_case: Bool) -> String {
    const plain = text.nfc(s)
    return match ignore_case {
        true => plain.lower()
        false => plain
    }
}

/// 在终端里把找到的文字标出来。
fn painted(line: String, word: String, on: Bool) -> String {
    if not on or word.is_empty() {
        return line
    }
    return text.replace(s: line, old: word, new: cli.paint(s: word, style: cli.Style.red, on: true))
}

/// 挑出来的行的统计。
record Tally {
    lines: I64
    words: I64
    chars: I64
    longest: String
    /// `longest` 有几个字。
    width: I64
}

fn tally() -> Tally {
    return Tally { lines: 0, words: 0, chars: 0, longest: "", width: 0 }
}

/// 加上一行。`full` 是 `false` 时只数行，不算别的。字数按看得见的字算，表情算一个。
fn (var t: Tally) add(line: String, full: Bool) {
    set t.lines = t.lines + 1
    if not full {
        return
    }
    const width = text.graphemes(line).len()
    set t.words = t.words + text.words(line).len()
    set t.chars = t.chars + width
    if width > t.width {
        set t.longest = line
        set t.width = width
    }
}

/// 排成对齐的几行。
fn (t: Tally) report() -> String {
    return cli.table([
        ["lines", text.thousands("\{t.lines}")],
        ["words", text.thousands("\{t.words}")],
        ["characters", text.thousands("\{t.chars}")],
        ["longest", t.longest],
    ])
}
