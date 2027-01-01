//! 词法分析（spec/grammar.md 第 2、3 节）。
//!
//! 产出的 `NL` 已按逻辑行规则处理：圆括号、方括号内的换行被忽略；以 `compensate`、
//! `after`、`\\` 开头的续接行并入上一行。

use crate::diag::{Diag, Fix};
use crate::token::{Comment, Kw, StrPart, Tok, Token, P};

/// 量的单位后缀。
pub const UNITS: &[&str] = &["ns", "us", "ms", "s", "min", "h", "tok"];

pub struct Lexed {
    pub tokens: Vec<Token>,
    /// 普通注释，按位置排序。
    pub comments: Vec<Comment>,
    pub diags: Vec<Diag>,
}

/// 对整个源文件做词法分析。
pub fn lex(src: &str) -> Lexed {
    Lexer::new(src, 1, 1, false).run()
}

/// 对插值里的表达式做词法分析；位置从 (`line`, `col`) 开始计。
pub fn lex_fragment(src: &str, line: u32, col: u32) -> Lexed {
    Lexer::new(src, line, col, true).run()
}

struct Lexer {
    c: Vec<char>,
    i: usize,
    line: u32,
    col: u32,
    /// 未闭合的括号，`true` 是 `(` 或 `[`，`false` 是 `{`。最内层是 `(` 或 `[` 时换行被忽略，
    /// 是 `{` 时不忽略（grammar.md 第 3 节规则 1、3），哪怕这个 `{` 写在圆括号里。
    open: Vec<bool>,
    toks: Vec<Token>,
    comments: Vec<Comment>,
    diags: Vec<Diag>,
    /// 当前词法单元的第一个字符。
    tok_start: usize,
    /// 下一个词法单元是否是本物理行的第一个。
    line_first: bool,
    indent: u32,
    fragment: bool,
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

impl Lexer {
    fn new(src: &str, line: u32, col: u32, fragment: bool) -> Self {
        Lexer {
            c: src.chars().collect(),
            i: 0,
            line,
            col,
            open: Vec::new(),
            toks: Vec::new(),
            comments: Vec::new(),
            diags: Vec::new(),
            tok_start: 0,
            line_first: true,
            indent: 0,
            fragment,
        }
    }

    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    fn peek_at(&self, n: usize) -> Option<char> {
        self.c.get(self.i + n).copied()
    }

    fn adv(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.i += 1;
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn err(&mut self, d: Diag) {
        self.diags.push(d);
    }

    fn push(&mut self, tok: Tok, line: u32, col: u32) {
        let first = self.line_first;
        self.line_first = false;
        let (start, end) = (self.tok_start, self.i);
        self.toks.push(Token { tok, line, col, first_on_line: first, indent: self.indent, cont_lines: Vec::new(), start, end });
    }

    /// `NL` 和 `Eof`：没有原文。
    fn push_mark(&mut self, tok: Tok, line: u32, col: u32) {
        let at = self.i;
        self.toks.push(Token { tok, line, col, first_on_line: false, indent: 0, cont_lines: Vec::new(), start: at, end: at });
    }

    fn push_nl(&mut self, line: u32, col: u32) {
        if self.open.last() != Some(&true) && matches!(self.toks.last(), Some(t) if t.tok != Tok::NL) {
            self.push_mark(Tok::NL, line, col);
        }
    }

    fn pop_nl(&mut self) {
        if matches!(self.toks.last(), Some(t) if t.tok == Tok::NL) {
            self.toks.pop();
        }
    }

    /// 数字出错后，把紧跟着的字母、数字、下划线一起吃掉，免得剩下的部分再引出一个错误。
    fn skip_ident_chars(&mut self) {
        while self.peek().is_some_and(is_ident_char) {
            self.adv();
        }
    }

    /// 读到行尾（不含换行符），去掉末尾的 `\r`。
    fn rest_of_line(&mut self) -> String {
        let mut s = String::new();
        while let Some(ch) = self.peek() {
            if ch == '\n' {
                break;
            }
            s.push(ch);
            self.adv();
        }
        while s.ends_with('\r') {
            s.pop();
        }
        s
    }

    fn word_at_cursor(&self, w: &str) -> bool {
        let n = w.chars().count();
        w.chars().enumerate().all(|(k, ch)| self.peek_at(k) == Some(ch))
            && !self.peek_at(n).is_some_and(is_ident_char)
    }

    fn run(mut self) -> Lexed {
        if !self.fragment {
            self.start_line();
        }
        while let Some(ch) = self.peek() {
            match ch {
                '\n' => {
                    let (l, c) = (self.line, self.col);
                    self.adv();
                    self.push_nl(l, c);
                    self.start_line();
                }
                '\r' | ' ' => {
                    self.adv();
                }
                '\t' => {
                    let (l, c) = (self.line, self.col);
                    self.err(Diag::new("X0010", l, c, "tabs are only allowed inside strings and comments").hint("use spaces for indentation and spacing"));
                    self.adv();
                }
                '/' if self.peek_at(1) == Some('/') => {
                    if self.peek_at(2) == Some('/') && self.peek_at(3) != Some('/') {
                        let (l, c) = (self.line, self.col);
                        self.err(
                            Diag::new("X0007", l, c, "a doc comment `///` must be on a line of its own")
                                .hint("move the `///` to the line above the declaration it describes; for a comment at the end of a line use `//`"),
                        );
                    }
                    let (line, col, own_line) = (self.line, self.col, self.line_first);
                    let text = self.rest_of_line().trim_end().to_string();
                    self.comments.push(Comment { line, col, own_line, text });
                }
                _ => self.token(),
            }
        }
        let (l, c) = (self.line, self.col);
        self.push_nl(l, c);
        self.push_mark(Tok::Eof, l, c);
        Lexed { tokens: self.toks, comments: self.comments, diags: self.diags }
    }

    /// 物理行开头：量缩进，处理文档注释行、多行字符串行和续接行。
    fn start_line(&mut self) {
        self.line_first = true;
        let mut n = 0;
        loop {
            match self.peek() {
                Some(' ') => {
                    self.adv();
                    n += 1;
                }
                Some('\t') => {
                    let (l, c) = (self.line, self.col);
                    self.err(Diag::new("X0010", l, c, "indentation cannot contain tabs").hint("indent with spaces only, 4 per level"));
                    self.adv();
                    n += 4;
                }
                _ => break,
            }
        }
        self.indent = n;
        self.tok_start = self.i;
        let (l, c) = (self.line, self.col);
        match (self.peek(), self.peek_at(1), self.peek_at(2), self.peek_at(3)) {
            (Some('/'), Some('/'), Some('/'), d) if d != Some('/') => {
                for _ in 0..3 {
                    self.adv();
                }
                if self.peek() == Some(' ') {
                    self.adv();
                }
                let text = self.rest_of_line();
                self.push(Tok::Doc(text), l, c);
            }
            (Some('\\'), Some('\\'), _, _) => {
                self.adv();
                self.adv();
                let text = self.rest_of_line();
                self.pop_nl();
                let line_first = self.line_first;
                if let Some(last) = self.toks.last_mut() {
                    if let Tok::MStr(s) = &mut last.tok {
                        let last_line = last.cont_lines.last().map_or(last.line, |x| x.0);
                        if last_line + 1 == l {
                            s.push('\n');
                            s.push_str(&text);
                            last.cont_lines.push((l, n));
                            self.line_first = false;
                            return;
                        }
                    }
                }
                self.line_first = line_first;
                self.push(Tok::MStr(text), l, c);
            }
            _ => {
                if self.word_at_cursor("compensate") || self.word_at_cursor("after") {
                    self.pop_nl();
                }
            }
        }
    }

    fn token(&mut self) {
        self.tok_start = self.i;
        let (l, c) = (self.line, self.col);
        let ch = self.peek().unwrap();
        if ch.is_ascii_alphabetic() || ch == '_' {
            let mut s = String::new();
            while let Some(x) = self.peek().filter(|x| is_ident_char(*x)) {
                s.push(x);
                self.adv();
            }
            let tok = Kw::from_str(&s).map_or(Tok::Ident(s), Tok::Kw);
            self.push(tok, l, c);
        } else if ch.is_ascii_digit() {
            self.number(l, c);
        } else if ch == '"' {
            self.string(l, c);
        } else if ch == '\'' {
            self.char_lit(l, c);
        } else if !ch.is_ascii() {
            let d = Diag::new("X0001", l, c, format!("non-ASCII character `{ch}` outside a string or comment"))
                .hint("names can only use English letters, digits and underscores; write other languages in strings or comments");
            let d = self.habit(d);
            self.err(d);
            self.adv();
        } else {
            self.punct(l, c);
        }
    }

    fn number(&mut self, l: u32, c: u32) {
        let radix = match (self.peek(), self.peek_at(1)) {
            (Some('0'), Some('x' | 'X')) => 16,
            (Some('0'), Some('b' | 'B')) => 2,
            _ => 10,
        };
        if radix != 10 {
            self.adv();
            self.adv();
            let mut raw = String::new();
            while let Some(x) = self.peek().filter(|x| x.is_digit(radix) || *x == '_') {
                raw.push(x);
                self.adv();
            }
            let digits: String = raw.chars().filter(|x| *x != '_').collect();
            let p = if radix == 16 { "0x" } else { "0b" };
            if digits.is_empty() || raw.ends_with('_') || raw.starts_with('_') {
                self.err(
                    Diag::new("X0004", l, c, format!("the number after `{p}` is not valid"))
                        .hint(format!("digits must follow `{p}` directly; an underscore can only stand between two digits")),
                );
                self.skip_ident_chars();
                return;
            }
            if radix == 2 && self.peek().is_some_and(|x| x.is_ascii_digit()) {
                self.err(Diag::new("X0004", l, c, "a binary number can only contain 0 and 1").hint("write other numbers in decimal or hexadecimal"));
                self.skip_ident_chars();
                return;
            }
            if self.peek().is_some_and(is_ident_char) {
                let mut suf = String::new();
                while let Some(x) = self.peek().filter(|x| is_ident_char(*x)) {
                    suf.push(x);
                    self.adv();
                }
                self.err(Diag::new("X0005", l, c, format!("a number cannot be followed by `{suf}`")).hint("hexadecimal and binary numbers cannot have a unit"));
                return;
            }
            self.push(Tok::Int(format!("{p}{digits}")), l, c);
            return;
        }
        let start = self.i;
        let mut float = false;
        while self.peek().is_some_and(|x| x.is_ascii_digit() || x == '_') {
            self.adv();
        }
        if self.peek() == Some('.') && self.peek_at(1).is_some_and(|x| x.is_ascii_digit()) {
            float = true;
            self.adv();
            while self.peek().is_some_and(|x| x.is_ascii_digit() || x == '_') {
                self.adv();
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let d1 = self.peek_at(1);
            let ok = d1.is_some_and(|x| x.is_ascii_digit())
                || (matches!(d1, Some('+' | '-')) && self.peek_at(2).is_some_and(|x| x.is_ascii_digit()));
            // `1e`、`1e+`、`1e_5`：像是指数，但缺少数字。`1em` 这类则按"不认识的后缀"处理。
            let bad = !ok && (matches!(d1, Some('+' | '-' | '_')) || !d1.is_some_and(is_ident_char));
            if bad {
                self.adv();
                if matches!(self.peek(), Some('+' | '-')) {
                    self.adv();
                }
                let raw: String = self.c[start..self.i].iter().collect();
                self.err(
                    Diag::new("X0004", l, c, format!("the exponent of `{raw}` has no digits"))
                        .hint("write the exponent as e followed by a number, such as 1e3 or 1.5e-3"),
                );
                self.skip_ident_chars();
                return;
            }
            if ok {
                float = true;
                self.adv();
                if matches!(self.peek(), Some('+' | '-')) {
                    self.adv();
                }
                while self.peek().is_some_and(|x| x.is_ascii_digit() || x == '_') {
                    self.adv();
                }
            }
        }
        let raw: String = self.c[start..self.i].iter().collect();
        if raw.ends_with('_') || raw.contains("_.") || raw.contains("._") || raw.contains("_e") || raw.contains("_E") {
            self.err(Diag::new("X0004", l, c, format!("misplaced underscore in the number `{raw}`")).hint("an underscore can only stand between two digits"));
            return;
        }
        let text: String = raw.chars().filter(|x| *x != '_').collect();
        if self.peek().is_some_and(is_ident_char) {
            let mut suf = String::new();
            while let Some(x) = self.peek().filter(|x| is_ident_char(*x)) {
                suf.push(x);
                self.adv();
            }
            if UNITS.contains(&suf.as_str()) {
                self.push(Tok::Qty { num: text, unit: suf }, l, c);
            } else {
                self.err(
                    Diag::new("X0005", l, c, format!("a number cannot be followed by `{suf}`"))
                        .hint("the units are ns, us, ms, s, min, h and tok, written directly after the number"),
                );
            }
            return;
        }
        self.push(if float { Tok::Float(text) } else { Tok::Int(text) }, l, c);
    }

    /// 读一个转义序列（反斜杠已读过）；插值不在这里处理。
    fn escape(&mut self) -> Option<char> {
        let (l, c) = (self.line, self.col.saturating_sub(1));
        let ch = self.peek()?;
        let out = match ch {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '0' => '\0',
            '\\' => '\\',
            '"' => '"',
            '\'' => '\'',
            'u' => {
                self.adv();
                if self.peek() != Some('{') {
                    self.err(Diag::new("X0003", l, c, "`\\u` must be followed by `{code point}`, such as `\\u{1F600}`"));
                    return None;
                }
                self.adv();
                let mut hex = String::new();
                while let Some(x) = self.peek().filter(|x| x.is_ascii_hexdigit()) {
                    hex.push(x);
                    self.adv();
                }
                if self.peek() != Some('}') {
                    self.err(Diag::new("X0003", l, c, "`\\u{...}` is not closed"));
                    return None;
                }
                self.adv();
                return match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(x) => Some(x),
                    None => {
                        self.err(Diag::new("X0003", l, c, format!("`\\u{{{hex}}}` is not a valid Unicode code point")));
                        None
                    }
                };
            }
            other => {
                self.adv();
                self.err(
                    Diag::new("X0003", l, c, format!("unknown escape `\\{other}`"))
                        .hint("the escapes are \\n \\r \\t \\0 \\\\ \\\" \\' \\u{code point}; to insert a value write \\{expression}"),
                );
                return None;
            }
        };
        self.adv();
        Some(out)
    }

    fn string(&mut self, l: u32, c: u32) {
        self.adv();
        let mut parts = Vec::new();
        let mut cur = String::new();
        loop {
            match self.peek() {
                None | Some('\n') => {
                    self.err(Diag::new("X0002", l, c, "the string is not closed").hint("a string must fit on one line; for several lines of text, start each line with `\\\\`"));
                    return;
                }
                Some('"') => {
                    self.adv();
                    break;
                }
                Some('\\') => {
                    self.adv();
                    if self.peek() == Some('{') {
                        self.adv();
                        let (il, ic) = (self.line, self.col);
                        let mut src = String::new();
                        let mut depth = 0;
                        loop {
                            match self.peek() {
                                None | Some('\n') => {
                                    self.err(Diag::new("X0006", il, ic, "the interpolation `\\{...}` is not closed"));
                                    return;
                                }
                                Some('"') => {
                                    self.err(Diag::new("X0006", il, ic, "an interpolation cannot contain a string literal").hint("put the string in a const first, then insert the const"));
                                    // 这一行剩下的引号已无法配对，跳过，免得引出一串连锁错误。
                                    self.rest_of_line();
                                    return;
                                }
                                Some('{') => depth += 1,
                                Some('}') if depth == 0 => {
                                    self.adv();
                                    break;
                                }
                                Some('}') => depth -= 1,
                                _ => {}
                            }
                            src.push(self.adv().unwrap());
                        }
                        if !cur.is_empty() {
                            parts.push(StrPart::Lit(std::mem::take(&mut cur)));
                        }
                        parts.push(StrPart::Interp { src, line: il, col: ic });
                    } else if let Some(x) = self.escape() {
                        cur.push(x);
                    }
                }
                Some(x) => {
                    cur.push(x);
                    self.adv();
                }
            }
        }
        if !cur.is_empty() || parts.is_empty() {
            parts.push(StrPart::Lit(cur));
        }
        self.push(Tok::Str(parts), l, c);
    }

    fn char_lit(&mut self, l: u32, c: u32) {
        self.adv();
        // 转义出错时 escape 已经报过 X0003，这里不再追加 X0002。
        let mut escape_failed = false;
        let value = match self.peek() {
            None | Some('\n') | Some('\'') => None,
            Some('\\') => {
                self.adv();
                if self.peek() == Some('{') {
                    self.err(
                        Diag::new("X0003", self.line, self.col.saturating_sub(1), "a character literal cannot contain an interpolation")
                            .hint("\\{...} only works in double-quoted strings"),
                    );
                    self.adv();
                    escape_failed = true;
                    None
                } else {
                    let v = self.escape();
                    escape_failed = v.is_none();
                    v
                }
            }
            Some(x) => {
                self.adv();
                Some(x)
            }
        };
        if escape_failed && self.peek() == Some('\'') {
            self.adv();
            return;
        }
        if self.peek() != Some('\'') || value.is_none() {
            if escape_failed {
                // 转义已报错，只把这个字面量剩下的部分跳过。
                while self.peek().is_some_and(|x| x != '\'' && x != '\n') {
                    self.adv();
                }
                if self.peek() == Some('\'') {
                    self.adv();
                }
                return;
            }
            let mut d = Diag::new("X0002", l, c, "the character literal is not closed, or does not hold exactly one character").hint("a character is one character in single quotes, such as 'x'; for more than one, write a string in double quotes");
            // `'abc'`：整个换成双引号。里面有 `\`、`"` 的不动，换了意思可能变。
            let body: Vec<char> = self.c[self.tok_start + 1..].iter().copied().take_while(|x| !matches!(x, '\'' | '\n')).collect();
            let closed = self.c.get(self.tok_start + 1 + body.len()) == Some(&'\'');
            if closed && !body.iter().any(|x| matches!(x, '\\' | '"')) {
                d = d.fix(Fix { line: l, col: c, len: body.len() as u32 + 2, replace: format!("\"{}\"", body.iter().collect::<String>()) });
            }
            self.err(d);
            while self.peek().is_some_and(|x| x != '\'' && x != '\n') {
                self.adv();
            }
            if self.peek() == Some('\'') {
                self.adv();
            }
            return;
        }
        self.adv();
        self.push(Tok::Char(value.unwrap()), l, c);
    }

    /// 游标处的字符在别的语言里有意思时，换上说得出 X 写法的提示。
    fn habit(&self, d: Diag) -> Diag {
        // 只往前看一小段：一行里有几千个认不出的字符时，不能每个都从行首看起。
        let before = self.c[..self.i].iter().rev().take(200).take_while(|x| **x != '\n').count();
        let line: String = self.c[self.i - before..self.i].iter().collect();
        let rest = &self.c[self.i..self.c.len().min(self.i + 200)];
        match crate::habits::symbol(rest, line.chars().last(), &line) {
            Some((hint, fix)) => {
                let fix = fix.map(|(len, replace)| Fix { line: d.line, col: d.col, len, replace });
                Diag { hint: Some(hint), fix, ..d }
            }
            None => d,
        }
    }

    fn punct(&mut self, l: u32, c: u32) {
        let ch = self.peek().unwrap();
        let (a1, a2) = (self.peek_at(1), self.peek_at(2));
        // 前一个词法单元是值的结尾时，`&`、`^` 是两边都要的运算符；否则是别的语言的写法（`&x`、`&mut`）。
        let after_value = matches!(
            self.toks.last().map(|t| &t.tok),
            Some(
                Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Qty { .. } | Tok::Str(_) | Tok::Char(_) | Tok::MStr(_)
                    | Tok::Kw(Kw::True | Kw::False | Kw::SelfKw)
                    | Tok::P(P::RParen | P::RBracket | P::RBrace | P::Question)
            )
        );
        let (p, n) = match (ch, a1, a2) {
            ('.', Some('.'), Some('=')) => (P::DotDotEq, 3),
            ('.', Some('.'), _) => (P::DotDot, 2),
            ('.', _, _) => (P::Dot, 1),
            ('=', Some('>'), _) => (P::FatArrow, 2),
            ('=', Some('='), _) => (P::EqEq, 2),
            ('=', _, _) => (P::Eq, 1),
            ('-', Some('>'), _) => (P::Arrow, 2),
            ('-', _, _) => (P::Minus, 1),
            ('!', Some('='), _) => (P::NotEq, 2),
            ('<', Some('='), _) => (P::Le, 2),
            ('<', Some('~'), _) => (P::RevAssign, 2),
            ('<', Some('<'), _) => (P::Shl, 2),
            ('<', _, _) => (P::Lt, 1),
            ('>', Some('='), _) => (P::Ge, 2),
            ('>', Some('>'), _) => (P::Shr, 2),
            ('>', _, _) => (P::Gt, 1),
            ('+', _, _) => (P::Plus, 1),
            ('*', _, _) => (P::Star, 1),
            ('/', _, _) => (P::Slash, 1),
            ('%', _, _) => (P::Percent, 1),
            ('?', _, _) => (P::Question, 1),
            ('|', _, _) => (P::Pipe, 1),
            ('@', _, _) => (P::At, 1),
            ('&', Some('&'), _) => {
                let d = self.habit(Diag::new("X0001", l, c, "unexpected character `&`"));
                self.err(d);
                self.adv();
                return;
            }
            ('&', _, _) if after_value => (P::Amp, 1),
            ('^', _, _) if after_value => (P::Caret, 1),
            ('~', _, _) if !after_value => (P::Tilde, 1),
            ('{', _, _) => (P::LBrace, 1),
            ('}', _, _) => (P::RBrace, 1),
            ('(', _, _) => (P::LParen, 1),
            (')', _, _) => (P::RParen, 1),
            ('[', _, _) => (P::LBracket, 1),
            (']', _, _) => (P::RBracket, 1),
            (',', _, _) => (P::Comma, 1),
            (':', _, _) => (P::Colon, 1),
            (';', _, _) => {
                self.adv();
                self.err(
                    Diag::new("X0021", l, c, "X does not use semicolons")
                        .hint("write one thing per line; the end of the line ends the statement")
                        .fix(Fix { line: l, col: c, len: 1, replace: String::new() }),
                );
                return;
            }
            (other, _, _) => {
                let d = self.habit(Diag::new("X0001", l, c, format!("unexpected character `{other}`")).hint("this character has no meaning in X"));
                self.err(d);
                self.adv();
                return;
            }
        };
        for _ in 0..n {
            self.adv();
        }
        // 关括号关到最近的同类开括号；配不上时由布局检查报 X0013，这里只求后面的换行处理不乱。
        let close = |open: &mut Vec<bool>, paren: bool| {
            if let Some(at) = open.iter().rposition(|&o| o == paren) {
                open.truncate(at);
            }
        };
        match p {
            P::LParen | P::LBracket => self.open.push(true),
            P::LBrace => self.open.push(false),
            P::RParen | P::RBracket => close(&mut self.open, true),
            P::RBrace => close(&mut self.open, false),
            _ => {}
        }
        self.push(Tok::P(p), l, c);
    }
}
