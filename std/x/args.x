// 标准库 std.args：命令行参数，自动写帮助（spec/std.md 第 37 节）。

use std.collections
use std.text

/// 一个选项或者一个位置参数。用 `args.flag`、`args.value`、`args.number`、`args.input` 得到，再用方法补充。
pub record Arg {
    /// 名字。选项写成 `--名字`，取结果时也用它。
    name: String
    /// 帮助里的说明。
    about: String
    /// 是哪一种。
    kind: Kind
    /// 单个字母的写法，例如 `-v`。
    letter: Option[Char]
    /// 没有写时用的值。
    fallback: Option[String]
    /// 一定要写。
    needed: Bool
    /// 可以写好几次。
    repeated: Bool
}

/// 参数的种类。
pub choice Kind {
    /// 开关，后面没有值。
    flag
    /// 后面跟一段文字。
    value
    /// 后面跟一个整数。
    number
    /// 位置参数，不写名字。
    input
}

/// 一个命令：它的选项、位置参数和子命令。
pub record Command {
    /// 名字，写在用法里。
    name: String
    /// 一句话说明。
    about: String
    /// 版本，有的话 `--version` 会显示它。
    release: Option[String]
    /// 选项和位置参数，按写的顺序。
    args: List[Arg]
    /// 子命令。
    commands: List[Command]
}

/// 读到的参数。
pub record Parsed {
    /// 用了哪个子命令；没有子命令时是空的。
    command: String
    /// 每个参数读到的值。开关出现一次算一个空的值。
    values: Map[String, List[String]]
}

/// 不用再往下做了：要显示帮助，或者参数写错了。
pub record Stop {
    /// 要显示的文字，末尾有换行。
    message: String
    /// 退出码：帮助和版本是 0，写错了是 2。
    code: I64
}

fn arg(name: String, about: String, kind: Kind) -> Arg {
    return Arg {
        name: name,
        about: about,
        kind: kind,
        letter: none,
        fallback: none,
        needed: false,
        repeated: false,
    }
}

/// 开关：写了就是开，后面没有值。
pub fn flag(name: String, about: String) -> Arg {
    return arg(name: name, about: about, kind: Kind.flag)
}

/// 后面跟一段文字的选项：`--name 值` 或者 `--name=值`。
pub fn value(name: String, about: String) -> Arg {
    return arg(name: name, about: about, kind: Kind.value)
}

/// 后面跟一个整数的选项，不是整数时报错。
pub fn number(name: String, about: String) -> Arg {
    return arg(name: name, about: about, kind: Kind.number)
}

/// 位置参数，按顺序写，不带名字。
pub fn input(name: String, about: String) -> Arg {
    return arg(name: name, about: about, kind: Kind.input)
}

/// 加上单个字母的写法：`short('v')` 是 `-v`。
pub fn (a: Arg) short(letter: Char) -> Arg {
    var out = a
    set out.letter = some(letter)
    return out
}

/// 没有写时用这个值。整数也写成文字。
pub fn (a: Arg) default(to: String) -> Arg {
    var out = a
    set out.fallback = some(to)
    return out
}

/// 一定要写，没有写时报错。
pub fn (a: Arg) required() -> Arg {
    var out = a
    set out.needed = true
    return out
}

/// 可以写好几次，用 `all` 取。位置参数写了它，就收下后面全部的。
pub fn (a: Arg) many() -> Arg {
    var out = a
    set out.repeated = true
    return out
}

/// 一个命令。
pub fn command(name: String, about: String, args: List[Arg]) -> Command {
    return Command { name: name, about: about, release: none, args: args, commands: [] }
}

/// 加上版本，`--version` 显示它。
pub fn (c: Command) version(release: String) -> Command {
    var out = c
    set out.release = some(release)
    return out
}

/// 加上子命令：`git add`、`git commit` 这样的。外层的选项写在子命令的名字前面。
pub fn (c: Command) with(commands: List[Command]) -> Command {
    var out = c
    out.commands.extend(commands)
    return out
}

fn (a: Arg) is_option() -> Bool {
    return a.kind != Kind.input
}

fn (a: Arg) takes_value() -> Bool {
    return a.kind == Kind.value or a.kind == Kind.number
}

/// 用法里的写法：`<file>...`、`[name]`。
fn (a: Arg) place() -> String {
    var dots = ""
    if a.repeated {
        set dots = "..."
    }
    if a.needed {
        return "<\{a.name}>\{dots}"
    }
    return "[\{a.name}]\{dots}"
}

/// 帮助里左边那一栏：`-o, --output <value>`。
fn (a: Arg) left() -> String {
    if not a.is_option() {
        return a.place()
    }
    var start = "    "
    if a.letter.is_some() {
        set start = "-\{a.letter.unwrap_or(' ')}, "
    }
    return match a.kind {
        value => "\{start}--\{a.name} <text>"
        number => "\{start}--\{a.name} <number>"
        _ => "\{start}--\{a.name}"
    }
}

/// 帮助的全文。`path` 是外层命令的名字，没有时写空的。
pub fn (c: Command) help() -> String {
    return c.help_in("")
}

fn (c: Command) help_in(path: String) -> String {
    var usage = "\{path}\{c.name} [options]"
    for a in c.args {
        if not a.is_option() {
            set usage = "\{usage} \{a.place()}"
        }
    }
    if not c.commands.is_empty() {
        set usage = "\{usage} <command>"
    }
    const parts = c.args.partition(|a| a.is_option())
    var options = parts.matched.map(|a| collections.pair(left: a.left(), right: a.notes()))
    if not c.taken("help") {
        var h = "    --help"
        if c.by_letter('h').is_none() {
            set h = "-h, --help"
        }
        options.push(collections.pair(left: h, right: "Show this help."))
    }
    if c.release.is_some() and not c.taken("version") {
        options.push(collections.pair(left: "    --version", right: "Show the version."))
    }
    const inputs = parts.rest.map(|a| collections.pair(left: a.left(), right: a.notes()))
    const commands = c.commands.map(|x| collections.pair(left: x.name, right: x.about))
    const head = section(title: "Arguments", rows: inputs)
    const body = section(title: "Options", rows: options)
    const tail = section(title: "Commands", rows: commands)
    return "\{c.about}\n\nUsage: \{usage}\n\{head}\{body}\{tail}"
}

/// 说明，后面注明没有写时用的值。
fn (a: Arg) notes() -> String {
    return match a.fallback {
        some(v) => "\{a.about} [default: \{v}]"
        none => a.about
    }
}

/// 帮助里的一节：左边对齐，没有内容时不写。
fn section(title: String, rows: List[collections.Pair[String, String]]) -> String {
    if rows.is_empty() {
        return ""
    }
    var width = 0
    for r in rows {
        const n = r.left.chars().len()
        // 太长的不参加对齐，说明换到下一行。
        if n > width and n <= 30 {
            set width = n
        }
    }
    var out = ["\n\{title}:\n"]
    for r in rows {
        if r.left.chars().len() > width {
            const blank = text.repeat(s: " ", times: width + 4)
            out.push("  \{r.left}\n\{blank}\{r.right}\n")
        } else {
            out.push("  \{text.pad_right(s: r.left, width: width, fill: ' ')}  \{r.right}\n")
        }
    }
    return text.join(parts: out, sep: "")
}

fn (c: Command) taken(name: String) -> Bool {
    return c.args.any(|a| a.is_option() and a.name == name)
}

fn (c: Command) by_letter(letter: Char) -> Option[Arg] {
    return c.args.find(|a| a.is_option() and a.letter == some(letter))
}

/// 照这个命令读 `argv`。要显示帮助、版本，或者写错时得到 `err(Stop)`：显示它的 `message`，用它的 `code` 退出。
///
/// 认得 `--name 值`、`--name=值`、`-n 值`、`-n值`，几个开关连写的 `-abc`，以及后面全是位置参数的 `--`。
pub fn (c: Command) parse(argv: List[String]) -> Result[Parsed, Stop] {
    return c.parse_in(argv: argv, path: "")
}

fn (c: Command) parse_in(argv: List[String], path: String) -> Result[Parsed, Stop] {
    var got = Parsed { command: "", values: Map.new() }
    for a in c.args {
        got.values.insert(key: a.name, value: [])
    }
    var inputs: List[String] = []
    var plain = false
    var i = 0
    while i < argv.len() {
        const word = argv[i]
        set i = i + 1
        if plain or not word.starts_with("-") or word == "-" or c.negative(word) {
            if plain or c.commands.is_empty() {
                inputs.push(word)
                continue
            }
            // 第一个不是选项的词是子命令，后面的都归它。
            const sub = c.commands.find(|x| x.name == word) else {
                const near = nearest(word: word, names: c.commands.map(|x| x.name))
                return err(c.wrong(path: path, why: "unknown command `\{word}`", near: near))
            }
            const outer = c.finish(got: got, inputs: inputs, path: path)?
            return ok(
                outer.joined(
                    name: sub.name,
                    inner: sub.parse_in(argv: argv.skip(i), path: "\{path}\{c.name} ")?,
                ),
            )
        }
        if word == "--" {
            set plain = true
            continue
        }
        if word.starts_with("--") {
            const at = text.find(s: word, part: "=").unwrap_or(word.len())
            const name = text.decode_lossy(word.bytes().slice(start: 2, end: at))
            const a = c.args.find(|x| x.is_option() and x.name == name) else {
                return err(c.other(name: name, path: path))
            }
            const given = text.split_once(s: word, sep: "=").map(|x| x.right)
            if a.takes_value() {
                const v = given else {
                    const next = argv.get(i) else {
                        return err(
                            c.wrong(path: path, why: "`--\{name}` needs a value", near: none),
                        )
                    }
                    set i = i + 1
                    got.add(a: a, v: next)
                    continue
                }
                got.add(a: a, v: v)
            } else if given.is_some() {
                return err(
                    c.wrong(path: path, why: "`--\{name}` does not take a value", near: none),
                )
            } else {
                got.add(a: a, v: "")
            }
            continue
        }
        // `-abc`：一个个字母看；要值的那个把后面剩下的当作值，没有剩下的就用下一个词。
        const letters = word.chars()
        var at = 1
        while at < letters.len() {
            const letter = letters[at]
            set at = at + 1
            const a = c.by_letter(letter) else {
                if letter == 'h' and not c.taken("help") {
                    return err(Stop { message: c.help_in(path), code: 0 })
                }
                return err(c.wrong(path: path, why: "unknown option `-\{letter}`", near: none))
            }
            if not a.takes_value() {
                got.add(a: a, v: "")
                continue
            }
            if at < letters.len() {
                got.add(a: a, v: text.from_chars(letters.skip(at)))
                break
            }
            const next = argv.get(i) else {
                return err(c.wrong(path: path, why: "`-\{letter}` needs a value", near: none))
            }
            set i = i + 1
            got.add(a: a, v: next)
            break
        }
    }
    if not c.commands.is_empty() {
        return err(c.wrong(path: path, why: "missing a command", near: none))
    }
    return c.finish(got: got, inputs: inputs, path: path)
}

/// 没有声明的选项：`--help`、`--version`，或者写错了。
fn (c: Command) other(name: String, path: String) -> Stop {
    if name == "help" {
        return Stop { message: c.help_in(path), code: 0 }
    }
    if name == "version" and c.release.is_some() {
        return Stop { message: "\{c.name} \{c.release.unwrap_or(c.name)}\n", code: 0 }
    }
    const names = c.args.filter(|x| x.is_option()).map(|x| x.name)
    return c.wrong(
        path: path,
        why: "unknown option `--\{name}`",
        near: nearest(word: name, names: names).map(|x| "--\{x}"),
    )
}

/// 写错了：说明原因，能猜到时说出像的那个，最后告诉怎么看帮助。
fn (c: Command) wrong(path: String, why: String, near: Option[String]) -> Stop {
    const program = "\{path}\{c.name}"
    const guess = match near {
        some(x) => " (did you mean `\{x}`?)"
        none => ""
    }
    return Stop {
        message: "\{program}: \{why}\{guess}\nTry `\{program} --help` for help.\n",
        code: 2,
    }
}

/// `-5` 是负数，除非有 `-5` 这个选项。
fn (c: Command) negative(word: String) -> Bool {
    const second = word.chars().get(1) else {
        return false
    }
    return match second {
        '0'..='9' => c.by_letter(second).is_none()
        _ => false
    }
}

fn (var p: Parsed) add(a: Arg, v: String) {
    var seen = p.values.get(a.name).unwrap_or([])
    seen.push(v)
    p.values.insert(key: a.name, value: seen)
}

/// 子命令的结果并进来。再里面还有一层时，名字写成 `remote add`。
fn (p: Parsed) joined(name: String, inner: Parsed) -> Parsed {
    var out = p
    set out.command = name
    if not inner.command.is_empty() {
        set out.command = "\{name} \{inner.command}"
    }
    for e in inner.values.entries() {
        out.values.insert(key: e.key, value: e.value)
    }
    return out
}

/// 分好位置参数，填上没有写的，再核对。
fn (c: Command) finish(got: Parsed, inputs: List[String], path: String) -> Result[Parsed, Stop] {
    var out = got
    const places = c.args.filter(|a| not a.is_option())
    var used = 0
    for p in places.enumerate() {
        const left = inputs.len() - used
        var n = 1
        if p.value.repeated {
            // 给后面的位置参数留下够用的。
            set n = left - (places.len() - p.index - 1)
        }
        if n > left {
            set n = left
        }
        for v in inputs.skip(used).take(n) {
            out.add(a: p.value, v: v)
            set used = used + 1
        }
    }
    if used < inputs.len() {
        return err(c.wrong(path: path, why: "unexpected argument `\{inputs[used]}`", near: none))
    }
    for a in c.args {
        const shown = a.shown()
        const seen = out.values.get(a.name).unwrap_or([])
        if seen.len() > 1 and a.takes_value() and not a.repeated {
            return err(c.wrong(path: path, why: "\{shown} can be given only once", near: none))
        }
        if seen.is_empty() {
            match a.fallback {
                some(v) => out.add(a: a, v: v)
                none => {
                    if a.needed {
                        return err(c.wrong(path: path, why: "missing \{shown}", near: none))
                    }
                }
            }
        }
        if a.kind == Kind.number {
            for v in seen {
                if text.parse_int(v).is_err() {
                    return err(
                        c.wrong(
                            path: path,
                            why: "\{shown} needs an integer, got `\{v}`",
                            near: none,
                        ),
                    )
                }
            }
        }
    }
    return ok(out)
}

/// 报错时怎么称呼它。
fn (a: Arg) shown() -> String {
    if a.is_option() {
        return "`--\{a.name}`"
    }
    return "<\{a.name}>"
}

fn (p: Parsed) found(name: String) -> List[String] {
    const seen = p.values.get(name) else {
        fail("args: there is no argument named `\{name}`")
    }
    return seen
}

/// 有没有写。没有声明过这个名字时断线，下面几个也一样。
pub fn (p: Parsed) has(name: String) -> Bool {
    return not p.found(name).is_empty()
}

/// 写了几次：`-vvv` 是 3。
pub fn (p: Parsed) count(name: String) -> I64 {
    return p.found(name).len()
}

/// 它的值；没有写、也没有 `default` 时是 `none`。
pub fn (p: Parsed) get(name: String) -> Option[String] {
    return p.found(name).last()
}

/// 它的每一个值。
pub fn (p: Parsed) all(name: String) -> List[String] {
    return p.found(name)
}

/// `args.number` 的值。
pub fn (p: Parsed) number(name: String) -> Option[I64] {
    return text.parse_int(p.found(name).last()?).ok()
}

/// 名字里和 `word` 最像的一个；差得太多时是 `none`。
fn nearest(word: String, names: List[String]) -> Option[String] {
    const best = names.min_by(|n| distance(a: word, b: n))?
    const d = distance(a: word, b: best)
    if d > 2 or d >= best.len() {
        return none
    }
    return some(best)
}

/// 改几个字能从 `a` 变成 `b`。
fn distance(a: String, b: String) -> I64 {
    const x = a.chars()
    const y = b.chars()
    var row = collections.range(start: 0, end: y.len() + 1)
    for c in x {
        var corner = row[0]
        set row[0] = corner + 1
        for j in 0..y.len() {
            var best = corner
            if c != y[j] {
                set best = best + 1
            }
            if row[j] + 1 < best {
                set best = row[j] + 1
            }
            if row[j + 1] + 1 < best {
                set best = row[j + 1] + 1
            }
            set corner = row[j + 1]
            set row[j + 1] = best
        }
    }
    return row[y.len()]
}
