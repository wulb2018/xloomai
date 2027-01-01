//! 别的语言的写法：语法错误报在这里时，说出 X 里该怎么写。
//!
//! 大模型没见过 X，会照别的语言的习惯写。诊断码和位置不变，只换提示；能机械改的再给出改法。
//! 名字、类型、方法写错的提示在 `x_sema` 的 habits.rs。

use crate::diag::Fix;
use crate::token::{Kw, Tok, Token, P};

pub(crate) struct Habit {
    pub hint: String,
    pub fix: Option<Fix>,
}

fn say(hint: impl Into<String>) -> Option<Habit> {
    Some(Habit { hint: hint.into(), fix: None })
}

fn swap(hint: impl Into<String>, fix: Option<Fix>) -> Option<Habit> {
    Some(Habit { hint: hint.into(), fix })
}

/// 把 `from` 到 `to`（含）换成 `replace`。不在同一行时没有改法。
fn span(from: &Token, to: &Token, replace: impl Into<String>) -> Option<Fix> {
    (from.line == to.line && to.end >= from.start).then(|| Fix { line: from.line, col: from.col, len: (to.end - from.start) as u32, replace: replace.into() })
}

fn insert(before: &Token, text: &str) -> Option<Fix> {
    Some(Fix { line: before.line, col: before.col, len: 0, replace: text.into() })
}

fn word(t: Option<&Token>) -> &str {
    match t.map(|t| &t.tok) {
        Some(Tok::Ident(s)) => s,
        _ => "",
    }
}

fn upper(t: Option<&Token>) -> bool {
    word(t).starts_with(|c: char| c.is_ascii_uppercase())
}

/// 出错的地方前后的记号。
struct Around<'a> {
    toks: &'a [Token],
    i: usize,
    /// 这一行的第一个记号。
    start: usize,
}

impl<'a> Around<'a> {
    fn t(&self) -> &'a Token {
        &self.toks[self.i]
    }

    fn is(&self, p: P) -> bool {
        self.t().tok == Tok::P(p)
    }

    /// 前面第 `n` 个记号，不出这一行。
    fn back(&self, n: usize) -> Option<&'a Token> {
        self.i.checked_sub(n).filter(|&k| k >= self.start).map(|k| &self.toks[k])
    }

    fn next(&self) -> Option<&'a Token> {
        self.toks.get(self.i + 1).filter(|n| n.tok != Tok::NL && n.tok != Tok::Eof)
    }

    fn was(&self, n: usize, p: P) -> bool {
        self.back(n).is_some_and(|t| t.tok == Tok::P(p))
    }

    /// 这一行从头数第 `n` 个记号，不超过出错的地方。
    fn head(&self, n: usize) -> Option<&'a Token> {
        self.toks.get(self.start + n).filter(|_| self.start + n <= self.i)
    }

    /// 这一行开头的几个字是不是在声明函数。
    fn in_signature(&self) -> bool {
        self.toks[self.start..self.i].iter().any(|t| matches!(t.tok, Tok::Kw(Kw::Fn | Kw::Tool | Kw::Act)))
    }

    /// `[from, to)` 是一个简单的位置（`a`、`a.b`、`self.a`）时，写出它。
    fn place(&self, from: usize, to: usize) -> Option<String> {
        let mut s = String::new();
        for t in self.toks.get(from..to)? {
            match &t.tok {
                Tok::Ident(n) => s.push_str(n),
                Tok::Kw(Kw::SelfKw) => s.push_str("self"),
                Tok::P(P::Dot) => s.push('.'),
                _ => return None,
            }
        }
        (!s.is_empty()).then_some(s)
    }
}

/// 两个记号紧挨着，例如 `+=` 里的 `+` 和 `=`。
fn touch(a: Option<&Token>, b: Option<&Token>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.line == b.line && a.end == b.start)
}

/// 期望 `want`、却遇到第 `i` 个记号时的提示。
pub(crate) fn at(toks: &[Token], i: usize, want: &str) -> Option<Habit> {
    let t = &toks[i];
    if t.tok == Tok::P(P::Slash) && toks.get(i + 1).is_some_and(|n| n.tok == Tok::P(P::Star) && touch(Some(t), Some(n))) {
        return say("注释写 `//`，每行都要写；X 没有 `/* ... */`");
    }
    let mut start = i;
    while start > 0 && toks[start - 1].tok != Tok::NL && toks[start - 1].line == t.line {
        start -= 1;
    }
    let a = Around { toks, i, start };
    let want = want.trim();
    if want.starts_with("声明（") {
        return declaration(&a);
    }
    if want.starts_with("线的成员（") {
        return member(&a);
    }
    operator(&a)
        .or_else(|| types(&a, want))
        .or_else(|| if want == "换行" { line_end(&a) } else { None })
        .or_else(|| wanted(&a, want))
}

/// X 没有的运算符。
fn operator(a: &Around) -> Option<Habit> {
    let t = a.t();
    let (p1, p2) = (a.back(1), a.back(2));
    let calc = |x: Option<&Token>| match x.map(|x| &x.tok) {
        Some(Tok::P(p @ (P::Plus | P::Minus | P::Star | P::Slash | P::Percent | P::Amp | P::Pipe | P::Caret | P::Shl | P::Shr))) => Some(p.as_str()),
        _ => None,
    };
    // `n += 1`
    if let (true, Some(op), true) = (a.is(P::Eq), calc(p1), touch(p1, Some(t))) {
        let from = if a.head(0).is_some_and(|x| x.tok == Tok::Kw(Kw::Set)) { a.start + 1 } else { a.start };
        let place = a.place(from, a.i - 1);
        let hint = match &place {
            Some(p) => format!("X 没有 `{op}=`：写成 `set {p} = {p} {op} ...`"),
            None => format!("X 没有 `{op}=`：写成 `set 变量 = 变量 {op} ...`"),
        };
        // 右边有别的运算时，直接接上去会改变先后。
        let single = matches!(a.toks.get(a.i + 2).map(|x| &x.tok), Some(Tok::NL | Tok::Eof));
        return swap(hint, place.filter(|_| single).and_then(|p| span(a.head(0)?, t, format!("set {p} = {p} {op}"))));
    }
    // `n++`、`n--`
    for (op, p) in [("+", P::Plus), ("-", P::Minus)] {
        let after = a.was(1, p) && a.is(p) && touch(p1, Some(t));
        let end = t.tok == Tok::NL && a.was(1, p) && a.was(2, p) && touch(p2, p1);
        if after || end {
            let last = if after { a.i - 1 } else { a.i - 2 };
            let place = a.place(a.start, last);
            let hint = format!("X 没有 `{op}{op}`：写成 `set {0} = {0} {op} 1`", place.as_deref().unwrap_or("n"));
            let stop = if after { Some(t) } else { p1 };
            return swap(hint, place.and_then(|p| span(a.head(0)?, stop?, format!("set {p} = {p} {op} 1"))));
        }
    }
    if a.is(P::Eq) && touch(p1, Some(t)) {
        if a.was(1, P::EqEq) {
            return swap("相等写作 `==`", span(p1?, t, "=="));
        }
        if a.was(1, P::NotEq) {
            return swap("不相等写作 `!=`", span(p1?, t, "!="));
        }
    }
    if a.is(P::Star) && a.was(1, P::Star) && touch(p1, Some(t)) {
        return say("X has no `**`: for integers write `n.pow(3)`, for F64 write `math.pow(base: ..., power: ...)` (`use std.math`)");
    }
    if a.is(P::Pipe) && a.next().is_some_and(|n| n.tok == Tok::P(P::Pipe) && touch(Some(t), Some(n))) {
        return swap("逻辑或写作 or", span(t, a.next()?, "or"));
    }
    if a.was(1, P::Question) && a.was(2, P::Question) && touch(p2, p1) {
        return say("X 没有 `??`：没有值时用默认值，写 `值.unwrap_or(默认值)`");
    }
    // `条件 ? 甲 : 乙`
    let ternary = a.was(1, P::Question) && a.toks[a.i..].iter().take_while(|x| x.line == t.line && x.tok != Tok::NL).any(|x| x.tok == Tok::P(P::Colon));
    if ternary {
        return say(CHOOSE);
    }
    if a.is(P::FatArrow) && a.toks[a.start..a.i].iter().any(|x| x.tok == Tok::P(P::LParen)) {
        let hint = "lambda 写成 `|x| 式子`";
        // `x =>`、`(x) =>`
        let (from, name) = if a.was(1, P::RParen) && a.was(3, P::LParen) { (a.back(3), word(p2)) } else { (p1, word(p1)) };
        let fix = if name.is_empty() { None } else { from.and_then(|f| span(f, t, format!("|{name}|"))) };
        return swap(hint, fix);
    }
    None
}

const CHOOSE: &str = "按条件选一个值用 `match`：`const x = match 条件 {`，下面各占一行写 `true => 甲`、`false => 乙`，最后 `}`";

/// 类型的写法：尖括号、`[T]`、`T[]`、`T?`。
fn types(a: &Around, want: &str) -> Option<Habit> {
    let t = a.t();
    let p1 = a.back(1);
    let generic = a.is(P::Lt) && (upper(p1) || (want == "`(`" && !word(p1).is_empty()));
    if generic {
        let mut fix = None;
        let mut inside = String::new();
        for x in &a.toks[a.i + 1..] {
            match &x.tok {
                Tok::Ident(n) => inside.push_str(n),
                Tok::P(P::Comma) => inside.push_str(", "),
                Tok::P(P::Gt) => {
                    fix = span(t, x, format!("[{inside}]"));
                    break;
                }
                _ => break,
            }
        }
        return swap("类型参数写在方括号里：`List[I64]`、`fn 名字[T](...)`", fix);
    }
    if a.is(P::Question) && upper(p1) && touch(p1, Some(t)) {
        let name = word(p1);
        return swap(format!("可能没有值的类型写作 `Option[{name}]`"), span(p1?, t, format!("Option[{name}]")));
    }
    if want != "类型" {
        return None;
    }
    match &t.tok {
        Tok::P(P::LBracket) => {
            let (n, close) = (a.next(), a.toks.get(a.i + 2));
            let name = word(n);
            let whole = upper(n) && close.is_some_and(|c| c.tok == Tok::P(P::RBracket));
            swap("列表的类型写作 `List[类型]`", if whole { span(t, close?, format!("List[{name}]")) } else { None })
        }
        Tok::P(P::RBracket) if a.was(1, P::LBracket) => {
            let name = word(a.back(2));
            let fix = if upper(a.back(2)) { span(a.back(2)?, t, format!("List[{name}]")) } else { None };
            swap("列表的类型写作 `List[类型]`", fix)
        }
        Tok::P(P::LParen) => say("X 没有元组：写一个 `record`，给每一项起名字"),
        Tok::P(P::LBrace) => say("映射的类型写作 `Map[键, 值]`；有固定字段的写一个 `record`，这里写它的名字"),
        Tok::P(P::Star) => say("X 没有指针和引用，直接写类型"),
        Tok::Kw(Kw::Fn) => say("函数不能当作参数、不能存起来：lambda 只能直接传给内置方法，例如 `xs.map(|x| x * 2)`。要按情况做不同的事，用一个 `choice` 和 `match`"),
        Tok::Kw(Kw::SelfKw) => say("写出类型的名字"),
        _ => None,
    }
}

/// 一句话没有在该换行的地方换行。
fn line_end(a: &Around) -> Option<Habit> {
    let t = a.t();
    let (first, p1) = (a.head(0)?, a.back(1));
    let second = a.i == a.start + 1;
    let named = |k: Kw| p1.is_some_and(|x| x.tok == Tok::Kw(k));
    // 一行的第一个字：`let n = 1`、`throw "a"`。
    if second || (a.i == a.start + 2 && matches!(word(Some(first)), "let" | "static")) {
        if let Some(h) = opening(a, first) {
            return Some(h);
        }
    }
    if a.is(P::Colon) && a.next().is_some_and(|n| touch(Some(t), Some(n))) {
        let n = a.next()?;
        if n.tok == Tok::P(P::Colon) {
            return swap("X 用点：`模块.名字`、`类型.分支`", span(t, n, "."));
        }
        if n.tok == Tok::P(P::Eq) && second {
            let name = word(Some(first));
            return swap("声明写 `const 名字 = 值`；以后要改的写 `var`", span(first, n, format!("const {name} =")));
        }
    }
    if a.is(P::Comma) {
        let end = matches!(a.toks.get(a.i + 1).map(|x| &x.tok), Some(Tok::NL | Tok::Eof));
        let hint = if end { "字段、分支各占一行，行尾不写逗号" } else { "字段、分支各占一行，之间不写逗号" };
        return swap(hint, if end { span(t, t, "") } else { None });
    }
    if a.was(1, P::LBrace) {
        let hint = if a.was(2, P::FatArrow) {
            "`{` 后面要换行，语句各占一行；只有一个式子时不写花括号：`分支 => 式子`"
        } else {
            "`{` 后面要换行，里面的语句各占一行，`}` 再另起一行"
        };
        return say(hint);
    }
    // `} elif 条件 {`
    if a.was(1, P::RBrace) {
        match word(Some(t)) {
            "elif" | "elsif" | "elseif" => return swap("写成 `} else if 条件 {`", span(t, t, "else if")),
            "catch" | "except" | "finally" | "rescue" => return say(NO_EXCEPTION),
            _ => {}
        }
        if t.tok == Tok::Kw(Kw::While) {
            return say("X 没有先做再判断的循环：写 `while true {`，在里面用 `if 条件 {` 加 `break`");
        }
    }
    match word(p1) {
        "await" => return swap("X 不写 await：直接调用，需要等的时候自己会等", before(p1?, t)),
        "new" => return swap("X 没有 new：记录写成 `类型 { 字段: 值 }`，空的映射写 `Map.new()`", before(p1?, t)),
        "typeof" | "sizeof" => return say("X 没有这个运算：类型在写代码时就确定了"),
        _ => {}
    }
    if t.tok == Tok::Kw(Kw::As) {
        return say("X 没有 `as` 转换：数字用 `widen(x)`（不会丢信息）或 `narrow[类型](x)?`，小数取整用 `round(x: 值)?`，变成文字写 `\"\\{x}\"`");
    }
    // `I64 a = 1`
    let after = a.next().is_some_and(|n| matches!(n.tok, Tok::P(P::Eq)));
    if second && upper(Some(first)) && !word(Some(t)).is_empty() && after {
        let (ty, name) = (word(Some(first)), word(Some(t)));
        return swap("类型写在名字后面：`const 名字: 类型 = 值`，以后要改的写 `var`", span(first, t, format!("const {name}: {ty}")));
    }
    // 记录的字段：`x: I64 = 1`
    if a.is(P::Eq) && !word(Some(first)).is_empty() && a.head(1).is_some_and(|x| x.tok == Tok::P(P::Colon)) {
        return say("记录的字段没有默认值：写一个函数来做这个记录，默认值写在函数里");
    }
    if let (Tok::Str(_), "f" | "r" | "b" | "s") = (&t.tok, word(p1)) {
        return fstring();
    }
    if named(Kw::Not) || t.tok == Tok::P(P::LBrace) {
        return None;
    }
    None
}

fn before(from: &Token, to: &Token) -> Option<Fix> {
    (from.line == to.line).then(|| Fix { line: from.line, col: from.col, len: (to.start - from.start) as u32, replace: String::new() })
}

fn fstring() -> Option<Habit> {
    say("字符串前面不写 f：插值写在普通的字符串里，`\"一共 \\{n} 个\"`")
}

const NO_EXCEPTION: &str = "X 没有异常：会失败的函数返回 `Result`，用 `?` 交给调用方，或者用 `match`、`else |e| { ... }` 处理";

/// 一行开头的字是别的语言的关键字。
fn opening(a: &Around, first: &Token) -> Option<Habit> {
    let t = a.t();
    match word(Some(first)) {
        "let" | "static" | "final" | "val" => {
            if word(a.head(1)) == "mut" {
                return swap("以后要改的写 `var 名字 = 值`", span(first, a.head(1)?, "var"));
            }
            swap("声明写 `const 名字 = 值`；以后要改的写 `var`", span(first, first, "const"))
        }
        "elif" | "elsif" | "elseif" => say("写成 `} else if 条件 {`，和前面的 `}` 在同一行"),
        "loop" | "forever" => swap("一直循环写 `while true {`，用 `break` 离开", span(first, first, "while true")),
        "until" => say("写成 `while not (条件) {`"),
        "unless" => say("写成 `if not (条件) {`"),
        "foreach" => swap("写成 `for x in 列表 {`", span(first, first, "for")),
        "switch" | "case" | "when" | "select" => say("写成 `match 值 {`，下面各占一行写 `分支 => 式子`，其余的写 `_ => 式子`"),
        "try" | "catch" | "except" | "finally" => say(NO_EXCEPTION),
        "throw" | "raise" => say("X 没有异常：返回 `err(原因)`，函数的返回类型写 `Result[类型, 错误的类型]`；程序写错了才用 `fail(\"原因\")`"),
        "panic" | "abort" => say("程序写错了用 `fail(\"原因\")`；可以预料的失败返回 `err(原因)`"),
        "del" | "delete" => say("从列表里去掉第 i 项写 `xs.remove(i)`，从映射里去掉写 `m.remove(键)`"),
        "assert" => swap("检查写成 `expect 条件`，只能写在测试里；普通代码里条件不成立就 `fail(\"原因\")`", span(first, first, "expect")),
        "print" | "echo" | "puts" | "println" => say("输出一行写 `log(\"文字\")`"),
        "func" | "def" | "function" | "lambda" => say("函数写在文件里或线里，写成 `fn 名字(参数: 类型) -> 类型 {`；函数里面不能再写函数"),
        "yield" => say("X 没有生成器：把结果放进一个列表再返回"),
        "defer" | "using" | "with" => say("不用写清理的代码：可撤销的操作在线停下时自动撤回"),
        "go" | "spawn" | "async" | "thread" => say("几件事同时做，写 `together { ... }`，每件一行"),
        "import" | "include" | "require" | "using_" => say("引入写在文件开头：`use std.math`"),
        "type" | "typedef" | "struct" | "class" | "enum" => say("类型写在文件里，不能写在函数里：`record`、`choice`"),
        "global" | "nonlocal" => say("线的字段直接用名字读，用 `set 名字 = 值` 改"),
        "await" => swap("X 不写 await：直接调用，需要等的时候自己会等", before(first, t)),
        "int" | "float" | "double" | "string" | "bool" | "boolean" | "long" | "char" | "auto" if a.next().is_some_and(|n| n.tok == Tok::P(P::Eq)) => {
            swap("声明写 `const 名字 = 值`；要写类型时写在名字后面：`const 名字: I64 = 值`", span(first, first, "const"))
        }
        _ => None,
    }
}

/// 按"期望什么"来认。
fn wanted(a: &Around, want: &str) -> Option<Habit> {
    let t = a.t();
    let p1 = a.back(1);
    let line = |k: Kw| a.toks[a.start..a.i].iter().any(|x| x.tok == Tok::Kw(k));
    match want {
        "表达式" => match &t.tok {
            Tok::Kw(Kw::If) => say(CHOOSE),
            Tok::P(P::LBrace) if a.was(1, P::Pipe) => say("lambda 的主体只能是一个式子，不能是 `{ ... }`：先写一个 fn，再写 `|x| 名字(x)`"),
            Tok::P(P::LBrace) if p1.is_some_and(|x| x.tok == Tok::Kw(Kw::Do)) => {
                say("`do` 后面是一个可撤销的调用，不是循环：循环写 `while 条件 {`")
            }
            Tok::P(P::LBrace) => say("X 没有映射的字面量：先写 `var m: Map[String, I64] = Map.new()`，再 `m.insert(key: ..., value: ...)`；记录写成 `类型 { 字段: 值 }`"),
            Tok::Kw(Kw::Fn) => say("X 没有匿名函数：传给内置方法的写成 `|x| 式子`，别的写成一个有名字的 fn"),
            _ => None,
        },
        "`)` 或 `,`" => {
            if a.is(P::Eq) && a.in_signature() && !line(Kw::Const) {
                return say("参数没有默认值：把参数写成 `Option[类型]`，在函数里用 `unwrap_or`；或者另写一个参数少的函数");
            }
            if a.is(P::Eq) && !word(p1).is_empty() {
                let next = a.next();
                let fix = p1.zip(next).and_then(|(p, n)| (p.line == n.line).then(|| Fix { line: p.line, col: p.col, len: (n.start - p.start) as u32, replace: format!("{}: ", word(p1)) }));
                return swap("参数写成 `名字: 值`", fix);
            }
            match (&t.tok, word(p1)) {
                (Tok::Str(_), "f" | "r" | "b") => fstring(),
                (Tok::Ident(_), "lambda") => say("lambda 写成 `|x| 式子`"),
                (Tok::Kw(Kw::For), _) => say("X 没有列表推导：写 `xs.map(|x| ...)`、`xs.filter(|x| ...)`"),
                (Tok::Kw(Kw::In), _) => say(CONTAINS),
                (Tok::Kw(Kw::As), _) => say("X 没有 `as` 转换：数字用 `widen(x)` 或 `narrow[类型](x)?`，变成文字写 `\"\\{x}\"`"),
                (Tok::P(P::LBrace), _) if a.was(1, P::Pipe) => say("lambda 的主体只能是一个式子，不能是 `{ ... }`：先写一个 fn，再写 `|x| 名字(x)`"),
                _ => None,
            }
        }
        "`)`" if a.is(P::Comma) => say("X 没有元组：几个值写成一个 `record`，或者同一种类型的写成列表 `[1, 2]`"),
        "`]` 或 `,`" | "`]`" if t.tok == Tok::Kw(Kw::For) => say("X 没有列表推导：写 `xs.map(|x| ...)`、`xs.filter(|x| ...)`"),
        "参数的名字" => match &t.tok {
            Tok::Kw(Kw::SelfKw) => {
                let next = a.toks.get(a.i + 1).filter(|n| n.tok == Tok::P(P::Comma)).and(a.toks.get(a.i + 2));
                swap(NO_SELF, next.and_then(|n| before(t, n)).or_else(|| span(t, t, "")))
            }
            Tok::Kw(Kw::Var) => say("参数不能改，直接写 `名字: 类型`；要改就先 `var 新名字 = 参数`"),
            Tok::P(P::Star | P::DotDot) => say("X 没有个数不定的参数：写成一个列表 `items: List[类型]`"),
            _ => None,
        },
        "循环变量的名字" => match &t.tok {
            Tok::P(P::LParen) if a.toks[a.i..].iter().take_while(|x| x.line == t.line).any(|x| x.tok == Tok::P(P::Comma)) => say(ONE_LOOP_NAME),
            Tok::P(P::LParen) => say("写成 `for i in 0..n {`"),
            Tok::Kw(Kw::Const | Kw::Var) => {
                let of = a.toks.get(a.i + 2).filter(|x| word(Some(x)) == "of");
                let fix = a.next().zip(of).and_then(|(n, of)| span(t, of, format!("{} in", word(Some(n)))));
                swap("循环变量不用声明：`for x in 列表 {`", fix.or_else(|| before(t, a.next()?)))
            }
            _ => None,
        },
        "`in`" if a.is(P::Comma) => say(ONE_LOOP_NAME),
        "`in`" if word(Some(t)) == "of" => swap("写成 `for x in 列表 {`", span(t, t, "in")),
        "`in`" if a.is(P::Eq) => say("写成 `for i in 0..n {`"),
        "`{`" => {
            if t.tok == Tok::Kw(Kw::In) {
                return say(CONTAINS);
            }
            if a.head(1).is_some_and(|x| word(Some(x)) == "let") {
                return say("X 没有 `if let`：写 `const x = 值 else { return ... }`，或者用 `match 值 {`，下面写 `some(x) => ...`、`none => ...`");
            }
            if a.is(P::Colon) {
                if a.was(1, P::RParen) && a.in_signature() {
                    return swap("返回类型写作 `-> 类型`", span(t, t, " ->"));
                }
                return say("块用花括号：`{` 写在这一行的末尾，`}` 另起一行，不用冒号");
            }
            if a.is(P::Eq) && a.in_signature() {
                return say("函数体写在花括号里：`{` 换行，`return 值` 换行，`}`");
            }
            if a.is(P::Eq) {
                return say("写成 `choice 名字 {`（几种情况）或 `record 名字 {`（几个字段），每个分支、字段一行");
            }
            if word(Some(t)) == "then" {
                return swap("不写 then，写 `{`", span(t, t, "{"));
            }
            None
        }
        "`:`" if a.is(P::Eq) => {
            let fix = p1.zip(a.next()).filter(|_| !word(p1).is_empty()).map(|(p, n)| Fix { line: p.line, col: p.col, len: (n.start - p.start) as u32, replace: format!("{}: ", word(p1)) });
            swap("字段写成 `名字: 值`", fix.filter(|_| a.next().is_some_and(|n| n.line == t.line)))
        }
        "`:`" if !word(p1).is_empty() && matches!(t.tok, Tok::Ident(_)) && a.i == a.start + 1 => {
            swap("字段写成 `名字: 类型`", span(p1?, p1?, format!("{}:", word(p1))))
        }
        w if w.starts_with("`:`（参数必须写类型）") => match word(p1) {
            "mut" | "ref" | "inout" => swap("参数不能改，直接写 `名字: 类型`；要改就先 `var 新名字 = 参数`", before(p1?, t)),
            _ => say("写成 `名字: 类型`，例如 `count: I64`"),
        },
        "字段的名字" if a.is(P::DotDot) => say("X 没有 `..其余字段`：先 `var 新的 = 旧的`，再 `set 新的.字段 = 值`；记录按值复制，旧的不变"),
        "常量的名字" | "变量的名字" if a.is(P::LParen) || a.is(P::LBracket) || a.is(P::LBrace) => {
            say("一次只能声明一个名字：先 `const p = 值`，再用 `p.字段` 或 `p[0]` 取出每一个")
        }
        "`=`" if a.is(P::Comma) => say("一行只能声明一个名字，分成几行写"),
        "`=`" if t.tok == Tok::NL && (line(Kw::Var) || line(Kw::Keep) || line(Kw::Const)) => say("声明时就要写初值，例如 `var n: I64 = 0`；还没有值的写成 `Option`，初值是 `none`"),
        "`=>`" => match word(p1) {
            "case" => swap("分支前面不写 case：`分支 => 式子`", before(p1?, t)),
            _ if a.is(P::Colon) => swap("分支写成 `分支 => 式子`", span(t, t, " =>")),
            _ if a.is(P::Arrow) => swap("分支写成 `分支 => 式子`", span(t, t, "=>")),
            _ if t.tok == Tok::Kw(Kw::If) => say("分支后面不能再加条件：把条件写进分支里面的 `if`"),
            _ => None,
        },
        "版本号 `@N`" => {
            let name = word(p1);
            swap(format!("线、接口、膜都要写版本：`{} @1 {{`", if name.is_empty() { "名字" } else { name }), insert(t, "@1 "))
        }
        w if w.contains("主版本号") => {
            let name = word(p1);
            let fix = (!name.is_empty()).then(|| span(p1?, p1?, format!("{name}@1"))).flatten();
            swap(format!("写上接口的版本：`{}@1`", if name.is_empty() { "接口" } else { name }), fix)
        }
        "模块的名字" => match &t.tok {
            Tok::P(P::LBrace | P::Star | P::LParen) => say("一个模块写一行 `use`，不能一次引入几个，也不能只引入其中的名字：`use std.math`，用的时候写 `math.max(...)`"),
            Tok::Str(_) => say("模块的名字不加引号，用点隔开：`use std.math`"),
            _ => None,
        },
        _ => None,
    }
}

const NO_SELF: &str = "参数里不写 self：线的工具和函数直接用字段的名字；给类型写的方法写成 `fn (p: 类型) 名字(参数: 类型) -> 类型 {`";
const CONTAINS: &str = "看列表里有没有，写 `xs.contains(x)`；映射写 `m.contains(键)`，数的范围写 `0 <= x and x < 9`";
const ONE_LOOP_NAME: &str = "`for` takes one name: for positions write `for p in xs.enumerate() {` and use `p.index` and `p.value`; for a map write `for e in m.entries() {` and use `e.key` and `e.value`";

/// 文件最外层。
fn declaration(a: &Around) -> Option<Habit> {
    let t = a.t();
    let fix = |w: &str| span(t, t, w);
    let drop = || a.next().and_then(|n| before(t, n));
    match &t.tok {
        Tok::P(P::At) => return say("X 没有装饰器：给大模型用的工具写成线里的 `tool`，说明写在上一行的 `///` 里"),
        Tok::Kw(Kw::From) => return say("写成 `use std.math`，用的时候写 `math.max(...)`"),
        Tok::Kw(Kw::Var | Kw::Keep) => return say("文件最外层只能写 `const`：会变的值写在线里，用 `var` 或 `keep`"),
        Tok::Kw(Kw::Tool) => return say("`tool` 写在线里：`strand 名字 @1 {` 里面"),
        Tok::Kw(Kw::If | Kw::For | Kw::While | Kw::Match | Kw::Return | Kw::Set | Kw::Do | Kw::Fire | Kw::Wait) => {
            return say("语句要写在函数里：`fn 名字() {` 里面")
        }
        _ => {}
    }
    match word(Some(t)) {
        "func" | "def" | "function" | "fun" | "proc" | "sub" => swap("函数写作 `fn 名字(参数: 类型) -> 类型 {`", fix("fn")),
        "struct" | "data" | "dataclass" => swap("有几个字段的类型写作 `record`，上一行写 `///` 说明", fix("record")),
        "class" | "object" => say("X 没有类：只有数据的写作 `record`；有状态、有操作的写作 `strand 名字 @1 {`"),
        "enum" | "union" | "variant" => swap("几种情况之一写作 `choice`，每个分支一行", fix("choice")),
        "trait" | "protocol" | "abstract" => swap("接口写作 `interface 名字 @1 {`", fix("interface")),
        "type" | "typedef" | "typealias" | "alias" | "newtype" => say("X 没有类型别名：要一种不会混用的新类型，写 `distinct UserId = I64`"),
        "impl" | "extend" | "extension" => say("方法一个一个写，不放在一起：`fn (p: 类型) 名字(参数: 类型) -> 类型 {`；线提供的接口写在线里，用 `give`"),
        "import" | "include" | "require" | "using" | "extern" => say("引入写作 `use std.math`，用的时候写 `math.max(...)`"),
        "export" | "public" | "open" => swap("让别的模块能用，写作 `pub`", fix("pub")),
        "private" | "protected" | "internal" => swap("不写 `pub` 就只有本模块能用", drop()),
        "async" | "suspend" | "coroutine" => swap("X 不分 async：普通的函数就能等，直接写 `fn`", drop()),
        "let" | "static" | "final" | "val" | "define" => swap("文件最外层的常量写作 `const`", fix("const")),
        "module" | "namespace" | "package" | "mod" => say("模块就是文件夹，不用声明；包的名字写在 `x.pack` 里"),
        "actor" | "service" | "agent" | "component" | "server" | "plugin" | "contract" => swap("有状态、能单独换掉的一部分写作 `strand 名字 @1 {`", fix("strand")),
        "macro" | "template" => say("X 没有宏，写一个函数"),
        "describe" | "it" | "suite" => say("测试写作 `test \"说明\" {`，放在名字以 `_test.x` 结尾的文件里"),
        "print" | "println" | "log" | "console" | "main" => say("语句要写在函数里；程序从线开始运行，没有 main"),
        "" => None,
        _ if a.next().is_some_and(|n| matches!(n.tok, Tok::P(P::LParen | P::Dot | P::Eq))) => say("语句要写在函数里：`fn 名字() {` 里面；文件里的常量写 `const 名字 = 值`"),
        _ => None,
    }
}

/// 线的里面。
fn member(a: &Around) -> Option<Habit> {
    let t = a.t();
    let fix = |w: &str| span(t, t, w);
    let drop = || a.next().and_then(|n| before(t, n));
    match &t.tok {
        Tok::P(P::At) => return say("X 没有装饰器：给大模型用的写作 `tool`，说明写在上一行的 `///` 里"),
        Tok::Kw(Kw::Provide) => return say("`provide` 写在 `weave { ... }` 里面"),
        Tok::Kw(Kw::Record | Kw::Choice | Kw::Interface | Kw::Distinct | Kw::Strand | Kw::Test) => return say("它写在文件最外层，不能写在线里"),
        Tok::Kw(Kw::If | Kw::For | Kw::While | Kw::Match | Kw::Set | Kw::Do | Kw::Fire | Kw::Wait) => {
            return say("语句要写在线的函数、工具或 `weave { ... }` 里面")
        }
        _ => {}
    }
    match word(Some(t)) {
        "func" | "def" | "function" | "fun" | "method" => swap("线自己用的函数写作 `fn`，给大模型用的写作 `tool`", fix("fn")),
        "init" | "constructor" | "new" | "setup" | "start" | "on_start" | "__init__" => say("启动时做的事写在 `weave { ... }` 里；字段的初值直接写在声明里：`var n: I64 = 0`"),
        "deinit" | "destructor" | "drop" | "teardown" | "stop" | "on_stop" | "close" => say("不用写清理的代码：用 `do` 做的事，线停下时自动撤回"),
        "impl" | "implements" => say("不用另写一块：在 `weave { ... }` 里写 `provide 键 = self`，再在线里直接写接口的 `fn` 和 `act`"),
        "async" | "suspend" => swap("X 不分 async：直接写 `tool` 或 `fn`", drop()),
        "private" | "protected" | "public" | "export" | "static" | "override" => swap("线的成员不写这个：只有 `tool` 和 `give` 提供的接口外面能用", drop()),
        "let" | "val" | "final" | "readonly" => swap("不变的写 `const`；会变的写 `var`，换版本、重启还要留着的写 `keep`", fix("const")),
        "state" | "store" | "field" | "property" | "prop" => say("会变的字段写 `var 名字: 类型 = 初值`；换版本、重启还要留着的写 `keep`"),
        "depends" | "requires" | "uses" | "inject" | "dependency" | "import" => say("依赖写作 `need 键: 接口@1`，例如 `need http: net.Http@1`"),
        "provides" | "exports" | "expose" => say("提供接口写作 `give 键: 接口@1`，再在 `weave { ... }` 里写 `provide 键 = self`"),
        "" => None,
        _ if a.next().is_some_and(|n| n.tok == Tok::P(P::Colon)) => say("字段前面要写 `var`、`keep` 或 `const`，还要有初值：`var 名字: 类型 = 值`"),
        _ => None,
    }
}

/// 上一行以冒号结尾、这一行缩进更深：像 Python 那样写的块。
pub(crate) fn colon_block(prev: Option<&Token>) -> Option<&'static str> {
    prev.filter(|p| p.tok == Tok::P(P::Colon)).map(|_| "块用花括号：把上一行末尾的 `:` 换成 `{`，块结束时另起一行写 `}`")
}

/// 类型的名字：X 里叫什么。第二项是能直接替换的名字。
pub fn type_name(name: &str) -> Option<(String, Option<&'static str>)> {
    let swap = |to: &'static str| Some((format!("X 里写作 `{to}`"), Some(to)));
    let also = |to: &'static str, hint: &str| Some((hint.to_string(), Some(to)));
    let say = |hint: &str| Some((hint.to_string(), None));
    match name {
        "int" | "Int" | "integer" | "Integer" | "long" | "Long" | "isize" | "usize" | "size_t" | "Isize" | "Usize" | "int64" | "Int64" | "BigInt" | "bigint" => swap("I64"),
        "int8" | "Int8" | "sbyte" => swap("I8"),
        "int16" | "Int16" | "short" | "Short" => swap("I16"),
        "int32" | "Int32" => swap("I32"),
        "byte" | "Byte" | "uint8" | "UInt8" | "Uint8" => swap("U8"),
        "uint16" | "UInt16" | "Uint16" => swap("U16"),
        "uint32" | "UInt32" | "Uint32" => swap("U32"),
        "uint" | "UInt" | "Uint" | "uint64" | "UInt64" | "Uint64" => swap("U64"),
        "float" | "Float" | "double" | "Double" | "float64" | "Float64" | "real" => swap("F64"),
        "float32" | "Float32" => swap("F32"),
        "number" | "Number" | "num" | "Num" => say("整数写 `I64`，小数写 `F64`"),
        "decimal" | "Decimal" => say("for exact decimals such as money, `use std.decimal` and write `decimal.parse(\"1.20\")?`"),
        "str" | "Str" | "text" | "Text" | "cstring" => swap("String"),
        "boolean" | "Boolean" => swap("Bool"),
        "rune" | "Rune" | "character" | "Character" => swap("Char"),
        "bytearray" | "ByteArray" | "buffer" | "Buffer" | "Blob" | "Uint8Array" => swap("Bytes"),
        "void" | "Void" | "unit" => also("Unit", "没有返回值时不写 `-> 类型`；在 `Result`、`Option` 里写 `Unit`"),
        "None" | "none" | "null" | "Null" | "nil" | "Nil" | "undefined" | "Nothing" => say("没有返回值时不写 `-> 类型`；可能没有值的写 `Option[类型]`"),
        "never" | "Never" => say("不返回的函数不写 `-> 类型`"),
        "Vec" | "vec" | "array" | "Array" | "ArrayList" | "Seq" | "Sequence" | "Slice" | "slice" | "Iterable" | "Iterator" | "Collection" | "vector" | "Vector" => {
            also("List", "列表写作 `List[类型]`")
        }
        "dict" | "Dict" | "Dictionary" | "dictionary" | "HashMap" | "Hashmap" | "BTreeMap" | "OrderedDict" | "TreeMap" | "Hash" | "hash" | "Record" => {
            also("Map", "映射写作 `Map[键, 值]`；有固定字段的写一个 `record`")
        }
        "Set" | "HashSet" | "BTreeSet" | "FrozenSet" => say("X 没有集合：用 `Map[值的类型, Bool]`，或者用 `List` 加 `contains`"),
        "Optional" | "optional" | "Maybe" | "Nullable" => also("Option", "可能没有值的类型写作 `Option[类型]`"),
        "Either" | "Expected" => also("Result", "可能失败的写作 `Result[类型, 错误的类型]`"),
        "Promise" | "Future" | "Task" | "Awaitable" | "Coroutine" => say("X 不分 async：直接写结果的类型，需要等的时候自己会等"),
        "Error" | "error" | "Exception" | "exception" | "Throwable" => say("错误的类型自己定：写一个 `choice`，每种失败一个分支；简单的用 `String`"),
        "any" | "Any" | "object" | "Object" | "unknown" | "Unknown" | "dynamic" | "Dynamic" => {
            say("X 没有任意类型：写出具体的类型；几种之一写一个 `choice`，形状不定的 JSON 用 `json.Value`")
        }
        "tuple" | "Tuple" => say("X 没有元组：写一个 `record`，给每一项起名字"),
        "Pair" => say("写一个 `record` 给两项起名字，或者写 `collections.Pair[甲, 乙]`（`use std.collections`）"),
        "Callable" | "Function" | "Func" | "Fn" | "FnMut" | "FnOnce" | "Closure" | "function" | "Action" | "Predicate" => {
            say("函数不能当作参数、不能存起来：lambda 只能直接传给内置方法。要按情况做不同的事，用一个 `choice` 和 `match`")
        }
        "Box" | "Rc" | "Arc" | "RefCell" | "Mutex" | "Ref" | "Ptr" | "Cell" | "Cow" => say("X 没有指针和锁，直接写里面的类型；线里的状态同一时刻只有一段代码在改"),
        "Date" | "DateTime" | "Datetime" | "datetime" | "date" => say("带年月日的时间写 `date.DateTime`（`use std.date`），一个时刻写 `time.Instant`（`use std.time`）"),
        "Time" | "Timestamp" | "Instant" | "SystemTime" => say("一个时刻写 `time.Instant`（`use std.time`），一段时间写 `Duration`"),
        "TimeDelta" | "timedelta" | "TimeSpan" | "Interval" => swap("Duration"),
        "Json" | "JSON" | "JsonValue" | "json" => say("形状不定的 JSON 写 `json.Value`（`use std.json`）；形状固定的写一个 `record`，用 `json.decode[类型](文字)`"),
        "Path" | "PathBuf" | "path" => also("String", "路径就是 `String`"),
        "Self" | "self" | "This" => say("写出类型的名字"),
        _ => None,
    }
}

/// 词法里认不出的字符：别的语言怎么用它，X 里怎么写。`rest` 从这个字符开始，`prev` 是紧挨着的前一个字符。
pub(crate) fn symbol(rest: &[char], prev: Option<char>, line_before: &str) -> Option<(String, Option<(u32, String)>)> {
    let next = rest.get(1).copied();
    let say = |h: &str| Some((h.to_string(), None));
    let swap = |h: &str, len: u32, to: &str| Some((h.to_string(), Some((len, to.to_string()))));
    let after = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ')' | ']');
    let last = line_before.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
    match rest[0] {
        '“' | '”' | '＂' | '「' => {
            // 整对引号一起换。
            let body: Vec<char> = rest[1..].iter().copied().take_while(|c| !matches!(c, '”' | '“' | '＂' | '」' | '"' | '\n')).collect();
            let closed = rest.get(body.len() + 1).is_some_and(|c| *c != '\n');
            let text = format!("\"{}\"", body.iter().collect::<String>());
            Some(("字符串用英文的双引号 `\"`".into(), closed.then(|| (body.len() as u32 + 2, text))))
        }
        '!' if matches!(last, "println" | "print" | "eprintln" | "eprint" | "dbg") => say("输出一行写 `log(\"文字\")`，插入值写 `log(\"n = \\{n}\")`"),
        '!' if matches!(last, "format") => say("插入值直接写在字符串里：`\"一共 \\{n} 个\"`"),
        '!' if matches!(last, "vec") => say("列表直接写 `[1, 2]`"),
        '!' if matches!(last, "panic" | "todo" | "unreachable") => say("写成 `fail(\"原因\")`，没有感叹号"),
        '!' if matches!(last, "assert" | "assert_eq") => say("检查写成 `expect 条件`，只能写在测试里"),
        '!' if prev.is_some_and(after) => say("取出可能没有的值，不写 `!`：交给调用方处理写 `值?`，有默认值写 `值.unwrap_or(默认值)`"),
        '!' => swap("取反写作 not", 1, "not "),
        '&' if next == Some('&') => swap("逻辑与写作 and", 2, "and"),
        '&' if prev == Some('&') => say("逻辑与写作 and"),
        '&' => {
            let word: String = rest[1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '_').collect();
            match word.as_str() {
                "self" => say(NO_SELF),
                "mut" if rest.get(5..9).is_some_and(|r| r.iter().collect::<String>() == "self") => say(NO_SELF),
                "mut" => swap("X 没有引用：参数不能改，直接写 `名字: 类型`", if rest.get(4) == Some(&' ') { 5 } else { 4 }, ""),
                _ => swap("X 没有引用，直接写后面的名字", 1, ""),
            }
        }
        '#' if next == Some('[') => say("X 没有属性标记：给模型看的说明写在上一行的 `///` 里"),
        '#' => {
            // `# 说明`、`## 说明` 都换成 `//`。
            let n = rest.iter().take_while(|c| **c == '#').count() as u32;
            swap("注释写 `//`", n, "//")
        }
        '`' => say("字符串用双引号，插入值写 `\"一共 \\{n} 个\"`；多行文字每行用 `\\\\` 开头"),
        '$' if next == Some('{') => say("插入值写作 `\\{n}`，写在双引号的字符串里"),
        '$' => swap("名字前面不写 `$`", 1, ""),
        '^' => say("X 没有指针；`^` 是按位异或，两边都要有数：`a ^ b`"),
        '~' => say("`~` 是按位取反，写在一个数前面：`~a`"),
        '\\' => say("一行写不下时，在圆括号或方括号里换行，行尾不写 `\\`"),
        c => punctuation(c, line_before),
    }
}

/// 中文标点、排版软件换掉的引号和横线。
fn punctuation(c: char, line_before: &str) -> Option<(String, Option<(u32, String)>)> {
    let to = match c {
        '，' | '、' => ",",
        '：' => ":",
        '（' => "(",
        '）' => ")",
        '｛' => "{",
        '｝' => "}",
        '【' | '［' => "[",
        '】' | '］' => "]",
        '」' => "\"",
        '‘' | '’' => "'",
        '＝' => "=",
        '＋' => "+",
        '－' | '–' | '—' | '−' => "-",
        '×' | '＊' => "*",
        '÷' | '／' => "/",
        '＜' => "<",
        '＞' => ">",
        '≤' => "<=",
        '≥' => ">=",
        '≠' => "!=",
        '？' => "?",
        '｜' => "|",
        '。' | '．' => ".",
        '\u{a0}' | '\u{3000}' => " ",
        '；' => return Some(("X 不使用分号，换行就是语句的结束".into(), Some((1, String::new())))),
        '！' => return Some(("取反写作 not".into(), None)),
        '\u{200b}' | '\u{feff}' => return Some(("这里有一个看不见的字符，删掉它".into(), Some((1, String::new())))),
        _ if line_before.contains("/*") || line_before.trim_start().starts_with('*') => {
            return Some(("注释写 `//`，每行都要写；X 没有 `/* ... */`".into(), None));
        }
        _ => return None,
    };
    let hint = if to == " " { "这是全角或不换行的空格，换成普通空格".to_string() } else { format!("这不是英文的符号，换成 `{to}`") };
    Some((hint, Some((1, to.to_string()))))
}
