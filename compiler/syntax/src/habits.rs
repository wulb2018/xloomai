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
        return say("write a comment with `//` on every line; X has no `/* ... */`");
    }
    let mut start = i;
    while start > 0 && toks[start - 1].tok != Tok::NL && toks[start - 1].line == t.line {
        start -= 1;
    }
    let a = Around { toks, i, start };
    let want = want.trim();
    if want.starts_with("a declaration (") {
        return declaration(&a);
    }
    if want.starts_with("a member of a strand (") {
        return member(&a);
    }
    operator(&a)
        .or_else(|| types(&a, want))
        .or_else(|| if want == "the end of the line" { line_end(&a) } else { None })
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
            Some(p) => format!("X has no `{op}=`: write `set {p} = {p} {op} ...`"),
            None => format!("X has no `{op}=`: write `set variable = variable {op} ...`"),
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
            let hint = format!("X has no `{op}{op}`: write `set {0} = {0} {op} 1`", place.as_deref().unwrap_or("n"));
            let stop = if after { Some(t) } else { p1 };
            return swap(hint, place.and_then(|p| span(a.head(0)?, stop?, format!("set {p} = {p} {op} 1"))));
        }
    }
    if a.is(P::Eq) && touch(p1, Some(t)) {
        if a.was(1, P::EqEq) {
            return swap("write equality as `==`", span(p1?, t, "=="));
        }
        if a.was(1, P::NotEq) {
            return swap("write inequality as `!=`", span(p1?, t, "!="));
        }
    }
    if a.is(P::Star) && a.was(1, P::Star) && touch(p1, Some(t)) {
        return say("X has no `**`: for integers write `n.pow(3)`, for F64 write `math.pow(base: ..., power: ...)` (`use std.math`)");
    }
    if a.is(P::Pipe) && a.next().is_some_and(|n| n.tok == Tok::P(P::Pipe) && touch(Some(t), Some(n))) {
        return swap("write logical or as or", span(t, a.next()?, "or"));
    }
    if a.was(1, P::Question) && a.was(2, P::Question) && touch(p2, p1) {
        return say("X has no `??`: to use a default when there is no value, write `value.unwrap_or(default)`");
    }
    // `条件 ? 甲 : 乙`
    let ternary = a.was(1, P::Question) && a.toks[a.i..].iter().take_while(|x| x.line == t.line && x.tok != Tok::NL).any(|x| x.tok == Tok::P(P::Colon));
    if ternary {
        return say("write `if x { a } else { b }`");
    }
    if a.is(P::FatArrow) && a.toks[a.start..a.i].iter().any(|x| x.tok == Tok::P(P::LParen)) {
        let hint = "write a lambda as `|x| expression`";
        // `x =>`、`(x) =>`
        let (from, name) = if a.was(1, P::RParen) && a.was(3, P::LParen) { (a.back(3), word(p2)) } else { (p1, word(p1)) };
        let fix = if name.is_empty() { None } else { from.and_then(|f| span(f, t, format!("|{name}|"))) };
        return swap(hint, fix);
    }
    None
}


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
        return swap("type parameters go in square brackets: `List[I64]`, `fn name[T](...)`", fix);
    }
    if a.is(P::Question) && upper(p1) && touch(p1, Some(t)) {
        let name = word(p1);
        return swap(format!("a type that may have no value is written `Option[{name}]`"), span(p1?, t, format!("Option[{name}]")));
    }
    if want != "a type" {
        return None;
    }
    match &t.tok {
        Tok::P(P::LBracket) => {
            let (n, close) = (a.next(), a.toks.get(a.i + 2));
            let name = word(n);
            let whole = upper(n) && close.is_some_and(|c| c.tok == Tok::P(P::RBracket));
            swap("a list type is written `List[Type]`", if whole { span(t, close?, format!("List[{name}]")) } else { None })
        }
        Tok::P(P::RBracket) if a.was(1, P::LBracket) => {
            let name = word(a.back(2));
            let fix = if upper(a.back(2)) { span(a.back(2)?, t, format!("List[{name}]")) } else { None };
            swap("a list type is written `List[Type]`", fix)
        }
        Tok::P(P::LParen) => say("X has no tuples: write a `record` and give each item a name"),
        Tok::P(P::LBrace) => say("a map type is written `Map[Key, Value]`; for fixed fields write a `record` and use its name here"),
        Tok::P(P::Star) => say("X has no pointers or references; write the type itself"),
        Tok::Kw(Kw::Fn) => say("a function cannot be a parameter or be stored: a lambda can only be passed directly to a built-in method, such as `xs.map(|x| x * 2)`. To do different things in different cases use a `choice` and `match`"),
        Tok::Kw(Kw::SelfKw) => say("write the name of the type"),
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
            return swap("X uses a dot: `module.name`, `Type.case`", span(t, n, "."));
        }
        if n.tok == Tok::P(P::Eq) && second {
            let name = word(Some(first));
            return swap("declare with `const name = value`, or `var` if it changes later", span(first, n, format!("const {name} =")));
        }
    }
    if a.is(P::Comma) {
        let end = matches!(a.toks.get(a.i + 1).map(|x| &x.tok), Some(Tok::NL | Tok::Eof));
        let hint = if end { "put each field or case on a line of its own, with no comma at the end" } else { "put each field or case on a line of its own, with no comma between them" };
        return swap(hint, if end { span(t, t, "") } else { None });
    }
    if a.was(1, P::LBrace) {
        let hint = if a.was(2, P::FatArrow) {
            "start a new line after `{` and put each statement on its own line; for a single expression leave out the braces: `case => expression`"
        } else {
            "start a new line after `{`, put each statement on its own line, and put `}` on a new line"
        };
        return say(hint);
    }
    // `} elif 条件 {`
    if a.was(1, P::RBrace) {
        match word(Some(t)) {
            "elif" | "elsif" | "elseif" => return swap("write `} else if condition {`", span(t, t, "else if")),
            "catch" | "except" | "finally" | "rescue" => return say(NO_EXCEPTION),
            _ => {}
        }
        if t.tok == Tok::Kw(Kw::While) {
            return say("X has no loop that tests at the end: write `while true {` with `if condition {` and `break` inside");
        }
    }
    match word(p1) {
        "await" => return swap("X has no await: call the function directly; it waits by itself when it has to", before(p1?, t)),
        "new" => return swap("X has no new: write a record as `Type { field: value }` and an empty map as `Map.new()`", before(p1?, t)),
        "typeof" | "sizeof" => return say("X has no such operator: types are fixed when the code is written"),
        _ => {}
    }
    if t.tok == Tok::Kw(Kw::As) {
        return say("X has no `as` conversion: for numbers use `widen(x)` (loses nothing) or `narrow[Type](x)?`, to round use `round(x: value)?`, for text write `\"\\{x}\"`");
    }
    // `I64 a = 1`
    let after = a.next().is_some_and(|n| matches!(n.tok, Tok::P(P::Eq)));
    if second && upper(Some(first)) && !word(Some(t)).is_empty() && after {
        let (ty, name) = (word(Some(first)), word(Some(t)));
        return swap("the type goes after the name: `const name: Type = value`, or `var` if it changes later", span(first, t, format!("const {name}: {ty}")));
    }
    // 记录的字段：`x: I64 = 1`
    if a.is(P::Eq) && !word(Some(first)).is_empty() && a.head(1).is_some_and(|x| x.tok == Tok::P(P::Colon)) {
        return say("fields of a record have no default values: write a function that makes the record and put the defaults there");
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
    say("no f before a string: interpolation works in ordinary strings, `\"\\{n} in total\"`")
}

const NO_EXCEPTION: &str = "X has no exceptions: a function that can fail returns `Result`; pass the failure to the caller with `?`, or handle it with `match` or `else |e| { ... }`";

/// 一行开头的字是别的语言的关键字。
fn opening(a: &Around, first: &Token) -> Option<Habit> {
    let t = a.t();
    match word(Some(first)) {
        "let" | "static" | "final" | "val" => {
            if word(a.head(1)) == "mut" {
                return swap("for a value that changes write `var name = value`", span(first, a.head(1)?, "var"));
            }
            swap("declare with `const name = value`, or `var` if it changes later", span(first, first, "const"))
        }
        "elif" | "elsif" | "elseif" => say("write `} else if condition {` on the same line as the `}` before it"),
        "loop" | "forever" => swap("to loop forever write `while true {`, and leave with `break`", span(first, first, "while true")),
        "until" => say("write `while not (condition) {`"),
        "unless" => say("write `if not (condition) {`"),
        "foreach" => swap("write `for x in list {`", span(first, first, "for")),
        "switch" | "case" | "when" | "select" => say("write `match value {`, then `case => expression` on lines of their own, and `_ => expression` for the rest"),
        "try" | "catch" | "except" | "finally" => say(NO_EXCEPTION),
        "throw" | "raise" => say("X has no exceptions: return `err(reason)` and give the function the return type `Result[Type, ErrorType]`; use `fail(\"reason\")` only for a bug in the program"),
        "panic" | "abort" => say("for a bug in the program use `fail(\"reason\")`; for a failure you can expect return `err(reason)`"),
        "del" | "delete" => say("to remove item i from a list write `xs.remove(i)`, from a map `m.remove(key)`"),
        "assert" => swap("write a check as `expect condition`, only in tests; in ordinary code use `fail(\"reason\")` when the condition is false", span(first, first, "expect")),
        "print" | "echo" | "puts" | "println" => say("to print a line write `log(\"text\")`"),
        "func" | "def" | "function" | "lambda" => say("functions go in a file or a strand, written `fn name(param: Type) -> Type {`; a function cannot contain another function"),
        "yield" => say("X has no generators: collect the results in a list and return it"),
        "defer" | "using" | "with" => say("no cleanup code is needed: undoable acts are undone when the strand stops"),
        "go" | "spawn" | "async" | "thread" => say("to do several things at once write `together { ... }`, one per line"),
        "import" | "include" | "require" | "using_" => say("imports go at the top of the file: `use std.math`"),
        "type" | "typedef" | "struct" | "class" | "enum" => say("types are declared in the file, not inside a function: `record`, `choice`"),
        "global" | "nonlocal" => say("read a field of the strand by its name, and change it with `set name = value`"),
        "await" => swap("X has no await: call the function directly; it waits by itself when it has to", before(first, t)),
        "int" | "float" | "double" | "string" | "bool" | "boolean" | "long" | "char" | "auto" if a.next().is_some_and(|n| n.tok == Tok::P(P::Eq)) => {
            swap("declare with `const name = value`; to give a type, put it after the name: `const name: I64 = value`", span(first, first, "const"))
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
        "an expression" => match &t.tok {
            Tok::P(P::LBrace) if a.was(1, P::Pipe) => say("the body of a lambda is one expression, not `{ ... }`: write a fn first, then `|x| name(x)`"),
            Tok::P(P::LBrace) if p1.is_some_and(|x| x.tok == Tok::Kw(Kw::Do)) => {
                say("`do` is followed by an undoable call, it is not a loop: write a loop as `while condition {`")
            }
            Tok::P(P::LBrace) => say("X has no map literals: write `var m: Map[String, I64] = Map.new()`, then `m.insert(key: ..., value: ...)`; write a record as `Type { field: value }`"),
            Tok::Kw(Kw::Fn) => say("X has no anonymous functions: for a built-in method write `|x| expression`, otherwise write a fn with a name"),
            _ => None,
        },
        "`)` or `,`" => {
            if a.is(P::Eq) && a.in_signature() && !line(Kw::Const) {
                return say("parameters have no default values: make the parameter an `Option[Type]` and use `unwrap_or` in the function, or write another function with fewer parameters");
            }
            if a.is(P::Eq) && !word(p1).is_empty() {
                let next = a.next();
                let fix = p1.zip(next).and_then(|(p, n)| (p.line == n.line).then(|| Fix { line: p.line, col: p.col, len: (n.start - p.start) as u32, replace: format!("{}: ", word(p1)) }));
                return swap("write an argument as `name: value`", fix);
            }
            match (&t.tok, word(p1)) {
                (Tok::Str(_), "f" | "r" | "b") => fstring(),
                (Tok::Ident(_), "lambda") => say("write a lambda as `|x| expression`"),
                (Tok::Kw(Kw::For), _) => say("X has no list comprehensions: write `xs.map(|x| ...)` or `xs.filter(|x| ...)`"),
                (Tok::Kw(Kw::In), _) => say(CONTAINS),
                (Tok::Kw(Kw::As), _) => say("X has no `as` conversion: for numbers use `widen(x)` or `narrow[Type](x)?`, for text write `\"\\{x}\"`"),
                (Tok::P(P::LBrace), _) if a.was(1, P::Pipe) => say("the body of a lambda is one expression, not `{ ... }`: write a fn first, then `|x| name(x)`"),
                _ => None,
            }
        }
        "`)`" if a.is(P::Comma) => say("X has no tuples: put the values in a `record`, or in a list `[1, 2]` if they have the same type"),
        "`]` or `,`" | "`]`" if t.tok == Tok::Kw(Kw::For) => say("X has no list comprehensions: write `xs.map(|x| ...)` or `xs.filter(|x| ...)`"),
        "the parameter name" => match &t.tok {
            Tok::Kw(Kw::SelfKw) => {
                let next = a.toks.get(a.i + 1).filter(|n| n.tok == Tok::P(P::Comma)).and(a.toks.get(a.i + 2));
                swap(NO_SELF, next.and_then(|n| before(t, n)).or_else(|| span(t, t, "")))
            }
            Tok::Kw(Kw::Var) => say("parameters cannot be changed, so write just `name: Type`; to change it, start with `var new_name = param`"),
            Tok::P(P::Star | P::DotDot) => say("X has no variable number of parameters: take a list `items: List[Type]`"),
            _ => None,
        },
        "the loop variable name" => match &t.tok {
            Tok::P(P::LParen) if a.toks[a.i..].iter().take_while(|x| x.line == t.line).any(|x| x.tok == Tok::P(P::Comma)) => say(TWO_LOOP_NAMES),
            Tok::P(P::LParen) => say("write `for i in 0..n {`"),
            Tok::Kw(Kw::Const | Kw::Var) => {
                let of = a.toks.get(a.i + 2).filter(|x| word(Some(x)) == "of");
                let fix = a.next().zip(of).and_then(|(n, of)| span(t, of, format!("{} in", word(Some(n)))));
                swap("the loop variable needs no declaration: `for x in list {`", fix.or_else(|| before(t, a.next()?)))
            }
            _ => None,
        },
        "`in`" if a.is(P::Comma) => say(TWO_LOOP_NAMES),
        "`in`" if word(Some(t)) == "of" => swap("write `for x in list {`", span(t, t, "in")),
        "`in`" if a.is(P::Eq) => say("write `for i in 0..n {`"),
        "`{`" if line(Kw::For) && word(Some(t)) == "downto" => say("to count down write `for i in (0..=n).reversed() {`"),
        "`{`" if line(Kw::For) && word(Some(t)) == "by" => say("to count in steps write `for i in 0..n step 2 {`"),
        "`{`" => {
            if t.tok == Tok::Kw(Kw::In) {
                return say(CONTAINS);
            }
            if a.head(1).is_some_and(|x| word(Some(x)) == "let") {
                return say(if a.head(0).is_some_and(|h| h.tok == Tok::Kw(Kw::While)) {
                    "write `while const x = value { ... }`"
                } else {
                    "write `if const x = value { ... }`"
                });
            }
            if a.is(P::Colon) {
                if a.was(1, P::RParen) && a.in_signature() {
                    return swap("write the return type as `-> Type`", span(t, t, " ->"));
                }
                return say("blocks use braces: `{` at the end of this line, `}` on a new line, no colon");
            }
            if a.is(P::Eq) && a.in_signature() {
                return say("the body of a function goes in braces: `{`, a new line, `return value`, a new line, `}`");
            }
            if a.is(P::Eq) {
                return say("write `choice Name {` for alternatives or `record Name {` for fields, with each case or field on its own line");
            }
            if word(Some(t)) == "then" {
                return swap("leave out then, and write `{`", span(t, t, "{"));
            }
            None
        }
        "`:`" if a.is(P::Eq) => {
            let fix = p1.zip(a.next()).filter(|_| !word(p1).is_empty()).map(|(p, n)| Fix { line: p.line, col: p.col, len: (n.start - p.start) as u32, replace: format!("{}: ", word(p1)) });
            swap("write a field as `name: value`", fix.filter(|_| a.next().is_some_and(|n| n.line == t.line)))
        }
        "`:`" if !word(p1).is_empty() && matches!(t.tok, Tok::Ident(_)) && a.i == a.start + 1 => {
            swap("write a field as `name: Type`", span(p1?, p1?, format!("{}:", word(p1))))
        }
        w if w.starts_with("`:` (a parameter must have a type)") => match word(p1) {
            "mut" | "ref" | "inout" => swap("parameters cannot be changed, so write just `name: Type`; to change it, start with `var new_name = param`", before(p1?, t)),
            _ => say("write `name: Type`, such as `count: I64`"),
        },
        "the field name" if a.is(P::DotDot) => say("X has no `..rest`: write `var new = old`, then `set new.field = value`; records are copied by value, so the old one stays the same"),
        "the constant name" | "the variable name" if a.is(P::LParen) || a.is(P::LBracket) || a.is(P::LBrace) => {
            say("declare one name at a time: write `const p = value`, then take each part with `p.field` or `p[0]`")
        }
        "`=`" if a.is(P::Comma) => say("declare one name per line; split this into several lines"),
        "`=`" if t.tok == Tok::NL && (line(Kw::Var) || line(Kw::Keep) || line(Kw::Const)) => say("a declaration needs an initial value, such as `var n: I64 = 0`; if there is no value yet, make it an `Option` and start with `none`"),
        "`=>`" => match word(p1) {
            "case" => swap("no case before a case: `case => expression`", before(p1?, t)),
            _ if a.is(P::Colon) => swap("write a case as `case => expression`", span(t, t, " =>")),
            _ if a.is(P::Arrow) => swap("write a case as `case => expression`", span(t, t, "=>")),
            _ if t.tok == Tok::Kw(Kw::If) => say("a condition cannot go here: write it in an `if` inside the case"),
            _ => None,
        },
        "a version `@N`" => {
            let name = word(p1);
            swap(format!("strands, interfaces and membranes need a version: `{} @1 {{`", if name.is_empty() { "Name" } else { name }), insert(t, "@1 "))
        }
        w if w.contains("major version") => {
            let name = word(p1);
            let fix = (!name.is_empty()).then(|| span(p1?, p1?, format!("{name}@1"))).flatten();
            swap(format!("add the version of the interface: `{}@1`", if name.is_empty() { "Interface" } else { name }), fix)
        }
        "the module name" => match &t.tok {
            Tok::P(P::LBrace | P::Star | P::LParen) => say("write one `use` line per module; you cannot import several at once or only some of its names: `use std.math`, then `math.max(...)`"),
            Tok::Str(_) => say("a module name has no quotes, and its parts are joined with dots: `use std.math`"),
            _ => None,
        },
        _ => None,
    }
}

const NO_SELF: &str = "leave out self: tools and functions of a strand use the names of its fields directly; write a method of a type as `fn (p: Type) name(param: Type) -> Type {`";
const CONTAINS: &str = "to look for an item in a list write `xs.contains(x)`, in a map `m.contains(key)`, in a range of numbers `0 <= x and x < 9`";
const TWO_LOOP_NAMES: &str = "write `for i, x in xs {` for positions or `for k, v in m {` for a map, without parentheses";

/// 文件最外层。
fn declaration(a: &Around) -> Option<Habit> {
    let t = a.t();
    let fix = |w: &str| span(t, t, w);
    let drop = || a.next().and_then(|n| before(t, n));
    match &t.tok {
        Tok::P(P::At) => return say("X has no decorators: write a tool for the model as `tool` in a strand, with its description in `///` on the line above"),
        Tok::Kw(Kw::From) => return say("write `use std.math`, then `math.max(...)`"),
        Tok::Kw(Kw::Var | Kw::Keep) => return say("only `const` is allowed at the top level of a file: keep changing values in a strand, with `var` or `keep`"),
        Tok::Kw(Kw::Tool) => return say("`tool` belongs in a strand: inside `strand Name @1 {`"),
        Tok::Kw(Kw::If | Kw::For | Kw::While | Kw::Match | Kw::Return | Kw::Set | Kw::Do | Kw::Fire | Kw::Wait) => {
            return say("statements belong in a function: inside `fn name() {`")
        }
        _ => {}
    }
    match word(Some(t)) {
        "func" | "def" | "function" | "fun" | "proc" | "sub" => swap("write a function as `fn name(param: Type) -> Type {`", fix("fn")),
        "struct" | "data" | "dataclass" => swap("write a type with several fields as `record`, with a `///` description on the line above", fix("record")),
        "class" | "object" => say("X has no classes: for data only write `record`; for state and operations write `strand Name @1 {`"),
        "enum" | "union" | "variant" => swap("write one of several alternatives as `choice`, one case per line", fix("choice")),
        "trait" | "protocol" | "abstract" => swap("write an interface as `interface Name @1 {`", fix("interface")),
        "type" | "typedef" | "typealias" | "alias" | "newtype" => say("X has no type aliases: for a new type that cannot be mixed up write `distinct UserId = I64`"),
        "impl" | "extend" | "extension" => say("write methods one by one, not in a group: `fn (p: Type) name(param: Type) -> Type {`; an interface that a strand provides goes in the strand, with `give`"),
        "import" | "include" | "require" | "using" | "extern" => say("write an import as `use std.math`, then use `math.max(...)`"),
        "export" | "public" | "open" => swap("to let other modules use it write `pub`", fix("pub")),
        "private" | "protected" | "internal" => swap("without `pub` only this module can use it", drop()),
        "async" | "suspend" | "coroutine" => swap("X has no async: ordinary functions can wait, so write just `fn`", drop()),
        "let" | "static" | "final" | "val" | "define" => swap("write a constant at the top level of a file as `const`", fix("const")),
        "module" | "namespace" | "package" | "mod" => say("a module is a folder and needs no declaration; the name of the package is in `x.pack`"),
        "actor" | "service" | "agent" | "component" | "server" | "plugin" | "contract" => swap("write a part that has state and can be replaced on its own as `strand Name @1 {`", fix("strand")),
        "macro" | "template" => say("X has no macros; write a function"),
        "describe" | "it" | "suite" => say("write a test as `test \"description\" {`, in a file whose name ends in `_test.x`"),
        "print" | "println" | "log" | "console" | "main" => say("statements belong in a function; a program starts from a strand, there is no main"),
        "" => None,
        _ if a.next().is_some_and(|n| matches!(n.tok, Tok::P(P::LParen | P::Dot | P::Eq))) => say("statements belong in a function: inside `fn name() {`; write a constant of the file as `const name = value`"),
        _ => None,
    }
}

/// 线的里面。
fn member(a: &Around) -> Option<Habit> {
    let t = a.t();
    let fix = |w: &str| span(t, t, w);
    let drop = || a.next().and_then(|n| before(t, n));
    match &t.tok {
        Tok::P(P::At) => return say("X has no decorators: write a tool for the model as `tool`, with its description in `///` on the line above"),
        Tok::Kw(Kw::Provide) => return say("`provide` belongs in `weave { ... }`"),
        Tok::Kw(Kw::Record | Kw::Choice | Kw::Interface | Kw::Distinct | Kw::Strand | Kw::Test) => return say("this belongs at the top level of the file, not in a strand"),
        Tok::Kw(Kw::If | Kw::For | Kw::While | Kw::Match | Kw::Set | Kw::Do | Kw::Fire | Kw::Wait) => {
            return say("statements belong in a function, a tool or `weave { ... }` of the strand")
        }
        _ => {}
    }
    match word(Some(t)) {
        "func" | "def" | "function" | "fun" | "method" => swap("write a function that only the strand uses as `fn`, and one for the model as `tool`", fix("fn")),
        "init" | "constructor" | "new" | "setup" | "start" | "on_start" | "__init__" => say("work at startup goes in `weave { ... }`; write the initial value of a field in its declaration: `var n: I64 = 0`"),
        "deinit" | "destructor" | "drop" | "teardown" | "stop" | "on_stop" | "close" => say("no cleanup code is needed: what was done with `do` is undone when the strand stops"),
        "impl" | "implements" => say("no separate block is needed: write `provide key = self` in `weave { ... }`, then the `fn` and `act` of the interface directly in the strand"),
        "async" | "suspend" => swap("X has no async: write just `tool` or `fn`", drop()),
        "private" | "protected" | "public" | "export" | "static" | "override" => swap("members of a strand do not use this: only `tool` and the interfaces provided with `give` are visible outside", drop()),
        "let" | "val" | "final" | "readonly" => swap("for a value that never changes write `const`; for one that changes `var`; for one that must survive replacement and restart `keep`", fix("const")),
        "state" | "store" | "field" | "property" | "prop" => say("write a changing field as `var name: Type = initial`; if it must survive replacement and restart use `keep`"),
        "depends" | "requires" | "uses" | "inject" | "dependency" | "import" => say("write a dependency as `need key: Interface@1`, such as `need http: net.Http@1`"),
        "provides" | "exports" | "expose" => say("to provide an interface write `give key: Interface@1`, then `provide key = self` in `weave { ... }`"),
        "" => None,
        _ if a.next().is_some_and(|n| n.tok == Tok::P(P::Colon)) => say("a field starts with `var`, `keep` or `const` and needs an initial value: `var name: Type = value`"),
        _ => None,
    }
}

/// 上一行以冒号结尾、这一行缩进更深：像 Python 那样写的块。
pub(crate) fn colon_block(prev: Option<&Token>) -> Option<&'static str> {
    prev.filter(|p| p.tok == Tok::P(P::Colon)).map(|_| "blocks use braces: change the `:` at the end of the line above to `{`, and close the block with `}` on a new line")
}

/// 类型的名字：X 里叫什么。第二项是能直接替换的名字。
pub fn type_name(name: &str) -> Option<(String, Option<&'static str>)> {
    let swap = |to: &'static str| Some((format!("in X this is written `{to}`"), Some(to)));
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
        "number" | "Number" | "num" | "Num" => say("write a whole number as `I64` and a fractional one as `F64`"),
        "decimal" | "Decimal" => say("for exact decimals such as money, `use std.decimal` and write `decimal.parse(\"1.20\")?`"),
        "str" | "Str" | "text" | "Text" | "cstring" => swap("String"),
        "boolean" | "Boolean" => swap("Bool"),
        "rune" | "Rune" | "character" | "Character" => swap("Char"),
        "bytearray" | "ByteArray" | "buffer" | "Buffer" | "Blob" | "Uint8Array" => swap("Bytes"),
        "void" | "Void" | "unit" => also("Unit", "for no return value leave out `-> Type`; inside `Result` and `Option` write `Unit`"),
        "None" | "none" | "null" | "Null" | "nil" | "Nil" | "undefined" | "Nothing" => say("for no return value leave out `-> Type`; for a value that may be missing write `Option[Type]`"),
        "never" | "Never" => say("for a function that never returns leave out `-> Type`"),
        "Vec" | "vec" | "array" | "Array" | "ArrayList" | "Seq" | "Sequence" | "Slice" | "slice" | "Iterable" | "Iterator" | "Collection" | "vector" | "Vector" => {
            also("List", "write a list as `List[Type]`")
        }
        "dict" | "Dict" | "Dictionary" | "dictionary" | "HashMap" | "Hashmap" | "BTreeMap" | "OrderedDict" | "TreeMap" | "Hash" | "hash" | "Record" => {
            also("Map", "write a map as `Map[Key, Value]`; for fixed fields write a `record`")
        }
        "Set" | "HashSet" | "BTreeSet" | "FrozenSet" => say("X has no sets: use `Map[Type, Bool]`, or a `List` with `contains`"),
        "Optional" | "optional" | "Maybe" | "Nullable" => also("Option", "write a type that may have no value as `Option[Type]`"),
        "Either" | "Expected" => also("Result", "write one that may fail as `Result[Type, ErrorType]`"),
        "Promise" | "Future" | "Task" | "Awaitable" | "Coroutine" => say("X has no async: write the type of the result; the call waits by itself when it has to"),
        "Error" | "error" | "Exception" | "exception" | "Throwable" => say("define your own error type: write a `choice` with a case for each failure, or use `String` for simple ones"),
        "any" | "Any" | "object" | "Object" | "unknown" | "Unknown" | "dynamic" | "Dynamic" => {
            say("X has no any type: write the actual type; for one of several write a `choice`, for JSON of any shape use `json.Value`")
        }
        "tuple" | "Tuple" => say("X has no tuples: write a `record` and give each item a name"),
        "Pair" => say("write a `record` that names both items, or `collections.Pair[A, B]` (`use std.collections`)"),
        "Callable" | "Function" | "Func" | "Fn" | "FnMut" | "FnOnce" | "Closure" | "function" | "Action" | "Predicate" => {
            say("a function cannot be a parameter or be stored: a lambda can only be passed directly to a built-in method. To do different things in different cases use a `choice` and `match`")
        }
        "Box" | "Rc" | "Arc" | "RefCell" | "Mutex" | "Ref" | "Ptr" | "Cell" | "Cow" => say("X has no pointers or locks; write the type inside. Only one piece of code changes the state of a strand at a time"),
        "Date" | "DateTime" | "Datetime" | "datetime" | "date" => say("for a date and time write `date.DateTime` (`use std.date`), for a moment `time.Instant` (`use std.time`)"),
        "Time" | "Timestamp" | "Instant" | "SystemTime" => say("for a moment write `time.Instant` (`use std.time`), for a length of time `Duration`"),
        "TimeDelta" | "timedelta" | "TimeSpan" | "Interval" => swap("Duration"),
        "Json" | "JSON" | "JsonValue" | "json" => say("for JSON of any shape write `json.Value` (`use std.json`); for a fixed shape write a `record` and use `json.decode[Type](text)`"),
        "Path" | "PathBuf" | "path" => also("String", "a path is a `String`"),
        "Self" | "self" | "This" => say("write the name of the type"),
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
            Some(("write strings with the plain double quote `\"`".into(), closed.then(|| (body.len() as u32 + 2, text))))
        }
        '!' if matches!(last, "println" | "print" | "eprintln" | "eprint" | "dbg") => say("to print a line write `log(\"text\")`, with a value `log(\"n = \\{n}\")`"),
        '!' if matches!(last, "format") => say("put the value directly in the string: `\"\\{n} in total\"`"),
        '!' if matches!(last, "vec") => say("write a list directly as `[1, 2]`"),
        '!' if matches!(last, "panic" | "todo" | "unreachable") => say("write `fail(\"reason\")`, without an exclamation mark"),
        '!' if matches!(last, "assert" | "assert_eq") => say("write a check as `expect condition`, only in tests"),
        '!' if prev.is_some_and(after) => say("to take a value that may be missing, do not write `!`: to pass the problem to the caller write `value?`, for a default `value.unwrap_or(default)`"),
        '!' => swap("write negation as not", 1, "not "),
        '&' if next == Some('&') => swap("write logical and as and", 2, "and"),
        '&' if prev == Some('&') => say("write logical and as and"),
        '&' => {
            let word: String = rest[1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '_').collect();
            match word.as_str() {
                "self" => say(NO_SELF),
                "mut" if rest.get(5..9).is_some_and(|r| r.iter().collect::<String>() == "self") => say(NO_SELF),
                "mut" => swap("X has no references: parameters cannot be changed, so write just `name: Type`", if rest.get(4) == Some(&' ') { 5 } else { 4 }, ""),
                _ => swap("X has no references; write just the name after it", 1, ""),
            }
        }
        '#' if next == Some('[') => say("X has no attributes: descriptions for the model go in `///` on the line above"),
        '#' => {
            // `# 说明`、`## 说明` 都换成 `//`。
            let n = rest.iter().take_while(|c| **c == '#').count() as u32;
            swap("write a comment with `//`", n, "//")
        }
        '`' => say("strings use double quotes, with values as `\"\\{n} in total\"`; for several lines of text start each line with `\\\\`"),
        '$' if next == Some('{') => say("insert a value with `\\{n}` in a double-quoted string"),
        '$' => swap("no `$` before a name", 1, ""),
        '^' => say("X has no pointers; `^` is bitwise xor and needs a number on each side: `a ^ b`"),
        '~' => say("`~` inverts the bits of a number and goes in front of it: `~a`"),
        '\\' => say("to continue on the next line, break inside ( ) or [ ], with no `\\` at the end"),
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
        '；' => return Some(("X does not use semicolons; the end of the line ends the statement".into(), Some((1, String::new())))),
        '！' => return Some(("write negation as not".into(), None)),
        '\u{200b}' | '\u{feff}' => return Some(("there is an invisible character here; delete it".into(), Some((1, String::new())))),
        _ if line_before.contains("/*") || line_before.trim_start().starts_with('*') => {
            return Some(("write a comment with `//` on every line; X has no `/* ... */`".into(), None));
        }
        _ => return None,
    };
    let hint = if to == " " { "this is a full-width or non-breaking space; use an ordinary space".to_string() } else { format!("this is not an ASCII symbol; use `{to}`") };
    Some((hint, Some((1, to.to_string()))))
}
