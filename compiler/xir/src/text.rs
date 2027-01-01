//! 读入 XIR 的文本格式（第 9 节）。
//!
//! 只检查写法（X1001、X1012、X1013，以及块的终结指令 X1007）；名字、类型、布局由 [`crate::verify`] 检查。

use x_syntax::Diag;

use crate::ir::*;
use crate::names::{lookup, BINARY, CONVERT, FCMP, ICMP, UNARY};

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    At(String),
    Str(String),
    /// 数字的原文（可能带负号），用到时再换算。
    Num(String),
    P(char),
    Arrow,
    Nl,
    Eof,
}

#[derive(Debug, Clone)]
struct Token {
    tok: Tok,
    pos: Pos,
}

fn diag(code: &'static str, pos: Pos, msg: impl Into<String>) -> Diag {
    Diag::new(code, pos.line, pos.col, msg)
}

fn lex(src: &str, diags: &mut Vec<Diag>) -> Vec<Token> {
    let cs: Vec<char> = src.strip_prefix('\u{feff}').unwrap_or(src).chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);
    let ident_start = |c: char| c.is_ascii_alphabetic() || c == '_';
    let ident_char = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    while i < cs.len() {
        let c = cs[i];
        let pos = Pos { line, col };
        let start = i;
        if c == '\n' {
            out.push(Token { tok: Tok::Nl, pos });
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c == ' ' || c == '\r' || c == '\t' {
            i += 1;
            col += 1;
            continue;
        }
        if c == '/' && cs.get(i + 1) == Some(&'/') {
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
            }
            continue;
        }
        let tok = if c == '"' {
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < cs.len() && cs[i] != '\n' {
                let ch = cs[i];
                i += 1;
                if ch == '"' {
                    closed = true;
                    break;
                }
                if ch != '\\' {
                    s.push(ch);
                    continue;
                }
                let e = cs.get(i).copied();
                i += 1;
                match e {
                    Some('\\') => s.push('\\'),
                    Some('"') => s.push('"'),
                    Some('n') => s.push('\n'),
                    Some('t') => s.push('\t'),
                    Some('r') => s.push('\r'),
                    Some('0') => s.push('\0'),
                    Some('u') if cs.get(i) == Some(&'{') => {
                        let mut j = i + 1;
                        let mut hex = String::new();
                        while j < cs.len() && cs[j].is_ascii_hexdigit() {
                            hex.push(cs[j]);
                            j += 1;
                        }
                        match (cs.get(j), u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)) {
                            (Some('}'), Some(ch)) => {
                                s.push(ch);
                                i = j + 1;
                            }
                            _ => diags.push(diag("X1001", pos, "\\u{...} in the string is not a valid code point")),
                        }
                    }
                    _ => diags.push(diag("X1001", pos, "unknown escape in the string")),
                }
            }
            if !closed {
                diags.push(diag("X1001", pos, "the string never ends"));
            }
            Tok::Str(s)
        } else if c == '@' {
            i += 1;
            while i < cs.len() && ident_char(cs[i]) {
                i += 1;
            }
            let name: String = cs[start + 1..i].iter().collect();
            if name.is_empty() {
                diags.push(diag("X1001", pos, "a name is missing after `@`"));
            }
            Tok::At(name)
        } else if c == '-' && cs.get(i + 1) == Some(&'>') {
            i += 2;
            Tok::Arrow
        } else if c.is_ascii_digit() || (c == '-' && cs.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            i += 1;
            while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_' || cs[i] == '.') {
                // 小数的指数部分可以带符号：1e-5
                i += 1;
                if i < cs.len() && (cs[i] == '-' || cs[i] == '+') && matches!(cs[i - 1], 'e' | 'E') && !cs[start..i].contains(&'x') {
                    i += 1;
                }
            }
            Tok::Num(cs[start..i].iter().collect())
        } else if ident_start(c) {
            while i < cs.len() && ident_char(cs[i]) {
                i += 1;
            }
            Tok::Ident(cs[start..i].iter().collect())
        } else if "(){}[],:=-".contains(c) {
            i += 1;
            Tok::P(c)
        } else {
            diags.push(diag("X1001", pos, format!("unknown character `{c}`")));
            i += 1;
            col += 1;
            continue;
        };
        col += (i - start) as u32;
        out.push(Token { tok, pos });
    }
    out.push(Token { tok: Tok::Nl, pos: Pos { line, col } });
    out.push(Token { tok: Tok::Eof, pos: Pos { line, col } });
    out
}

fn parse_int(text: &str) -> Result<i128, String> {
    let (neg, body) = match text.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, text),
    };
    let body: String = body.chars().filter(|c| *c != '_').collect();
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16)
    } else {
        body.parse::<i128>()
    }
    .map_err(|_| format!("`{text}` is not an integer, or it is too large"))?;
    Ok(if neg { -v } else { v })
}

type R<T> = Result<T, ()>;

struct Parser {
    toks: Vec<Token>,
    i: usize,
    diags: Vec<Diag>,
}

/// 读入文本格式。返回读到的单元（出错时尽量读完）和写法上的错误。
pub fn parse(src: &str) -> (Unit, Vec<Diag>) {
    let mut diags = Vec::new();
    let toks = lex(src, &mut diags);
    let mut p = Parser { toks, i: 0, diags };
    let unit = p.unit();
    let mut diags = p.diags;
    diags.sort_by_key(|d| (d.line, d.col));
    (unit, diags)
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    fn peek_at(&self, k: usize) -> &Tok {
        &self.toks[(self.i + k).min(self.toks.len() - 1)].tok
    }

    fn pos(&self) -> Pos {
        self.toks[self.i].pos
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.i].clone();
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
        t
    }

    fn err<T>(&mut self, pos: Pos, msg: impl Into<String>) -> R<T> {
        self.diags.push(diag("X1001", pos, msg));
        Err(())
    }

    fn err_here<T>(&mut self, what: &str) -> R<T> {
        let shown = match self.peek() {
            Tok::Ident(s) => format!(" `{s}`"),
            Tok::At(s) => format!(" `@{s}`"),
            Tok::Str(_) => " a string".into(),
            Tok::Num(s) => format!(" `{s}`"),
            Tok::P(c) => format!(" `{c}`"),
            Tok::Arrow => " `->`".into(),
            Tok::Nl => " the end of the line".into(),
            Tok::Eof => " the end of the file".into(),
        };
        let pos = self.pos();
        self.err(pos, format!("expected {what}, found{shown}"))
    }

    fn skip_nl(&mut self) {
        while *self.peek() == Tok::Nl {
            self.bump();
        }
    }

    fn skip_line(&mut self) {
        while !matches!(self.peek(), Tok::Nl | Tok::Eof) {
            self.bump();
        }
        if *self.peek() == Tok::Nl {
            self.bump();
        }
    }

    fn end_line(&mut self) -> R<()> {
        match self.peek() {
            Tok::Nl => {
                self.bump();
                Ok(())
            }
            Tok::Eof => Ok(()),
            _ => self.err_here("the end of the line"),
        }
    }

    fn is_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == kw)
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        let is = self.is_kw(kw);
        if is {
            self.bump();
        }
        is
    }

    fn kw(&mut self, kw: &str) -> R<()> {
        if self.is_kw(kw) {
            self.bump();
            Ok(())
        } else {
            self.err_here(&format!(" `{kw}`"))
        }
    }

    fn p(&mut self, c: char) -> R<()> {
        if *self.peek() == Tok::P(c) {
            self.bump();
            Ok(())
        } else {
            self.err_here(&format!(" `{c}`"))
        }
    }

    fn eat(&mut self, c: char) -> bool {
        if *self.peek() == Tok::P(c) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn arrow(&mut self) -> R<()> {
        if *self.peek() == Tok::Arrow {
            self.bump();
            Ok(())
        } else {
            self.err_here(" `->`")
        }
    }

    fn ident(&mut self) -> R<String> {
        match self.peek().clone() {
            Tok::Ident(s) => {
                self.bump();
                Ok(s)
            }
            _ => self.err_here("a name"),
        }
    }

    fn at(&mut self) -> R<String> {
        match self.peek().clone() {
            Tok::At(s) if !s.is_empty() => {
                self.bump();
                Ok(s)
            }
            _ => self.err_here("a name starting with @"),
        }
    }

    fn string(&mut self) -> R<String> {
        match self.peek().clone() {
            Tok::Str(s) => {
                self.bump();
                Ok(s)
            }
            _ => self.err_here("a string"),
        }
    }

    fn int(&mut self) -> R<i128> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Num(s) => {
                self.bump();
                match parse_int(&s) {
                    Ok(v) => Ok(v),
                    Err(m) => {
                        self.diags.push(diag("X1012", pos, m));
                        Err(())
                    }
                }
            }
            _ => self.err_here("an integer"),
        }
    }

    /// 非负整数（大小、对齐、偏移）。
    fn uint(&mut self) -> R<u64> {
        let pos = self.pos();
        let v = self.int()?;
        u64::try_from(v).map_err(|_| self.diags.push(diag("X1012", pos, format!("{v} cannot be negative"))))
    }

    fn uint_text(&mut self, s: &str, pos: Pos) -> R<u64> {
        match parse_int(s).ok().and_then(|v| u64::try_from(v).ok()) {
            Some(v) => Ok(v),
            None => self.err(pos, format!("`{s}` is not a non-negative integer")),
        }
    }

    /// `@1`：版本号、主版本号。
    fn version(&mut self) -> R<u32> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::At(s) => {
                self.bump();
                match s.parse::<u32>() {
                    Ok(v) => Ok(v),
                    Err(_) => self.err(pos, format!("`@{s}` is not a version; write @ followed by an integer")),
                }
            }
            _ => self.err_here("a version (such as @1)"),
        }
    }

    /// `@0`：偏移。
    fn at_offset(&mut self) -> R<u64> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::At(s) => {
                self.bump();
                self.uint_text(&s, pos)
            }
            _ => self.err_here("an offset (such as @8)"),
        }
    }

    fn mtype(&mut self) -> R<MType> {
        let pos = self.pos();
        let s = self.ident()?;
        match MType::from_name(&s) {
            Some(t) => Ok(t),
            None => self.err(pos, format!("`{s}` is not a machine type; use one of i8 i16 i32 i64 f32 f64 ptr")),
        }
    }

    fn mtypes(&mut self) -> R<Vec<MType>> {
        self.p('(')?;
        let mut out = Vec::new();
        if !self.eat(')') {
            loop {
                out.push(self.mtype()?);
                if self.eat(')') {
                    break;
                }
                self.p(',')?;
            }
        }
        Ok(out)
    }

    fn value(&mut self) -> R<Value> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Ident(s) => match as_value(&s) {
                Some(v) => {
                    self.bump();
                    Ok(v)
                }
                None => self.err(pos, format!("`{s}` is not a value; a value is v followed by a number, such as v3")),
            },
            _ => self.err_here("a value (such as v3)"),
        }
    }

    fn values_in_parens(&mut self) -> R<Vec<Value>> {
        self.p('(')?;
        let mut out = Vec::new();
        if !self.eat(')') {
            loop {
                out.push(self.value()?);
                if self.eat(')') {
                    break;
                }
                self.p(',')?;
            }
        }
        Ok(out)
    }

    /// `键.名字`
    fn key_ref(&mut self) -> R<KeyRef> {
        let pos = self.pos();
        let s = self.ident()?;
        match s.split_once('.') {
            Some((k, n)) if !k.is_empty() && !n.is_empty() && !n.contains('.') => {
                Ok(KeyRef { key: k.to_string(), name: n.to_string(), pos })
            }
            _ => self.err(pos, format!("write `{s}` as `dependency_key.name`")),
        }
    }

    fn named_params(&mut self) -> R<Vec<(String, String)>> {
        self.p('(')?;
        let mut out = Vec::new();
        if !self.eat(')') {
            loop {
                let n = self.ident()?;
                self.p(':')?;
                let t = self.string()?;
                out.push((n, t));
                if self.eat(')') {
                    break;
                }
                self.p(',')?;
            }
        }
        Ok(out)
    }

    /// 是不是一个顶层声明的开头（用来在缺少 `}` 时停下）。
    fn at_top_decl(&self) -> bool {
        let Tok::Ident(s) = self.peek() else { return false };
        let next = self.peek_at(1);
        match s.as_str() {
            "type" | "iface" | "membrane" | "strand" | "test" => matches!(next, Tok::Str(_)),
            "target" => matches!(next, Tok::Ident(_)),
            "expect" => matches!(next, Tok::Num(_)),
            "data" | "func" => matches!(next, Tok::At(_)),
            "extern" => matches!(next, Tok::Ident(f) if f == "func"),
            _ => false,
        }
    }

    /// `{` 之后的若干行，直到 `}`。每行交给 `line` 处理；某一行出错时跳过这一行。
    fn body(&mut self, mut line: impl FnMut(&mut Self) -> R<()>) {
        if self.p('{').is_err() || self.end_line().is_err() {
            self.skip_line();
        }
        loop {
            self.skip_nl();
            if self.eat('}') {
                let _ = self.end_line();
                return;
            }
            if *self.peek() == Tok::Eof || self.at_top_decl() {
                let pos = self.pos();
                let _ = self.err::<()>(pos, "missing `}`");
                return;
            }
            if line(self).is_err() {
                self.skip_line();
            }
        }
    }

    // ------------------------------------------------------------ 单元

    fn unit(&mut self) -> Unit {
        let mut u = Unit::default();
        self.skip_nl();
        let pos = self.pos();
        if self.kw("xir").is_err() {
            return u;
        }
        match self.peek().clone() {
            Tok::Num(v) => {
                self.bump();
                match Version::from_text(&v) {
                    Some(ver) => u.version = ver,
                    None => {
                        self.diags.push(diag("X1013", pos, format!("XIR {v} is not supported; 0.1 and 0.2 are supported")));
                        return u;
                    }
                }
            }
            _ => {
                let _ = self.err_here::<()>("a version (such as 0.1)");
                return u;
            }
        }
        if self.end_line().is_err() {
            return u;
        }
        self.skip_nl();
        if self.kw("unit").is_err() {
            return u;
        }
        match self.string() {
            Ok(n) => u.name = n,
            Err(()) => return u,
        }
        if self.is_kw("library") {
            self.bump();
            u.library = true;
        } else if self.is_kw("test") {
            self.bump();
            u.test = true;
        }
        if self.end_line().is_err() {
            self.skip_line();
        }
        loop {
            self.skip_nl();
            let pos = self.pos();
            let kw = match self.peek() {
                Tok::Eof => break,
                Tok::Ident(s) => s.clone(),
                _ => {
                    let _ = self.err_here::<()>("a declaration (source, type, iface, membrane, data, extern, strand, func)");
                    self.skip_line();
                    continue;
                }
            };
            let r = match kw.as_str() {
                "source" => self.source(u.sources.len()).map(|s| u.sources.push(s)),
                "type" => self.type_decl().map(|t| u.types.push(t)),
                "iface" => self.iface().map(|i| u.ifaces.push(i)),
                "membrane" => self.membrane().map(|m| u.membranes.push(m)),
                "data" => self.data().map(|d| u.data.push(d)),
                "extern" => self.extern_().map(|e| u.externs.push(e)),
                "strand" => {
                    let s = self.strand();
                    if u.strand.is_some() {
                        self.diags.push(diag("X1011", pos, "a unit can have only one strand"));
                    } else if let Ok(s) = s {
                        u.strand = Some(s);
                    }
                    Ok(())
                }
                "func" => self.func().map(|f| u.funcs.push(f)),
                "target" => self.test_target().map(|t| u.targets.push(t)),
                "test" => self.test_decl().map(|t| u.tests.push(t)),
                "expect" => self.expect_decl().map(|e| u.expects.push(e)),
                _ => self.err_here("a declaration (source, type, iface, membrane, data, extern, strand, func; a test unit also has target, test, expect)"),
            };
            if r.is_err() {
                self.skip_line();
            }
        }
        u
    }

    /// `source 编号 "路径"`（13.12）：编号从 0 连续。
    fn source(&mut self, next: usize) -> R<Source> {
        let pos = self.pos();
        self.kw("source")?;
        let n = self.uint()?;
        if n != next as u64 {
            return self.err(pos, format!("source files are numbered from 0 without gaps: expected {next} here"));
        }
        Ok(Source { path: self.string()?, pos })
    }

    /// `target tN "线的全名" { tool ...; give ... }`（14.1）。
    fn test_target(&mut self) -> R<TestTarget> {
        let pos = self.pos();
        self.kw("target")?;
        let name = self.ident()?;
        let strand = self.string()?;
        let mut t = TestTarget { name, strand, pos, ..TestTarget::default() };
        self.body(|p| {
            let lpos = p.pos();
            match p.ident()?.as_str() {
                "tool" => {
                    let name = p.ident()?;
                    let params = p.named_params()?;
                    p.arrow()?;
                    let ret = p.string()?;
                    t.tools.push(TargetTool { name, params, ret, pos: lpos });
                }
                "give" => {
                    let key = p.ident()?;
                    let iface = p.string()?;
                    let major = p.version()?;
                    t.gives.push(Give { key, iface, major, many: false, pos: lpos });
                }
                other => return p.err(lpos, format!("`{other}` cannot be in a target block; use tool or give")),
            }
            p.end_line()
        });
        Ok(t)
    }

    /// `test "说明" @函数 at "文件:行:列"`（14.1）。
    fn test_decl(&mut self) -> R<TestDecl> {
        let pos = self.pos();
        self.kw("test")?;
        let desc = self.string()?;
        let func = self.at()?;
        self.kw("at")?;
        let at = self.string()?;
        self.end_line()?;
        Ok(TestDecl { desc, func, at, pos })
    }

    /// `expect 编号 at "位置" "源码" { show "源码" "类型" at 偏移 ... }`（14.1）。
    fn expect_decl(&mut self) -> R<Expect> {
        let pos = self.pos();
        self.kw("expect")?;
        let id = self.uint()?;
        self.kw("at")?;
        let at = self.string()?;
        let source = self.string()?;
        let mut shows = Vec::new();
        self.body(|p| {
            let lpos = p.pos();
            p.kw("show")?;
            let source = p.string()?;
            let ty = p.string()?;
            p.kw("at")?;
            let offset = p.uint()?;
            shows.push(Show { source, ty, offset, pos: lpos });
            p.end_line()
        });
        Ok(Expect { id, at, source, shows, pos })
    }

    fn type_decl(&mut self) -> R<TypeDecl> {
        let pos = self.pos();
        self.kw("type")?;
        let name = self.string()?;
        let kind_pos = self.pos();
        let kind = self.ident()?;
        let kind = match kind.as_str() {
            "distinct" => {
                let base = self.string()?;
                self.end_line()?;
                TypeKind::Distinct { base }
            }
            "record" | "choice" => {
                self.kw("size")?;
                let size = self.uint()?;
                self.kw("align")?;
                let align = self.uint()?;
                if kind == "record" {
                    let mut fields = Vec::new();
                    self.body(|p| {
                        let f = p.field_layout()?;
                        fields.push(f);
                        p.end_line()
                    });
                    TypeKind::Record { size, align, fields }
                } else {
                    let mut variants = Vec::new();
                    self.body(|p| {
                        let name = p.ident()?;
                        let mut fields = Vec::new();
                        if p.eat('(') {
                            loop {
                                fields.push(p.field_layout()?);
                                if p.eat(')') {
                                    break;
                                }
                                p.p(',')?;
                            }
                        }
                        variants.push(Variant { name, fields });
                        p.end_line()
                    });
                    TypeKind::Choice { size, align, variants }
                }
            }
            other => return self.err(kind_pos, format!("`{other}` is not a kind of type; use record, choice or distinct")),
        };
        Ok(TypeDecl { name, kind, pos })
    }

    fn field_layout(&mut self) -> R<FieldLayout> {
        let name = self.ident()?;
        self.p(':')?;
        let ty = self.string()?;
        let offset = self.at_offset()?;
        Ok(FieldLayout { name, ty, offset })
    }

    fn iface(&mut self) -> R<Iface> {
        let pos = self.pos();
        self.kw("iface")?;
        let name = self.string()?;
        let major = self.version()?;
        let remote = self.is_kw("remote");
        if remote {
            self.bump();
        }
        let mut members = Vec::new();
        self.body(|p| {
            let mpos = p.pos();
            let kind = match p.ident()?.as_str() {
                "fn" => MemberKind::Fn,
                "act" => MemberKind::Act,
                other => return p.err(mpos, format!("`{other}` is not an interface member; use fn or act")),
            };
            let name = p.ident()?;
            let params = p.named_params()?;
            p.arrow()?;
            let ret = p.string()?;
            let (mut pay, mut fire, mut commutes) = (false, false, false);
            if p.is_kw("uses") {
                p.bump();
                loop {
                    let epos = p.pos();
                    match p.ident()?.as_str() {
                        "pay" => pay = true,
                        "fire" => fire = true,
                        other => return p.err(epos, format!("`{other}` is not an effect; use pay or fire")),
                    }
                    if !p.eat(',') {
                        break;
                    }
                }
            }
            if p.is_kw("commutes") {
                p.bump();
                commutes = true;
            }
            if kind == MemberKind::Act && (pay || fire) {
                return p.err(mpos, "an act member has no uses: being undoable is what act means");
            }
            if kind == MemberKind::Fn && commutes {
                return p.err(mpos, "only an act member can have commutes");
            }
            members.push(IfaceMember { kind, name, params, ret, pay, fire, commutes, pos: mpos });
            p.end_line()
        });
        Ok(Iface { name, major, remote, members, pos })
    }

    fn membrane(&mut self) -> R<Membrane> {
        let pos = self.pos();
        self.kw("membrane")?;
        let name = self.string()?;
        let major = self.version()?;
        let mut source = String::new();
        let mut fields = Vec::new();
        self.body(|p| {
            let lpos = p.pos();
            match p.ident()?.as_str() {
                "from" => {
                    p.kw("shared")?;
                    source = p.string()?;
                }
                "field" => {
                    let name = p.ident()?;
                    p.p(':')?;
                    let ty = p.string()?;
                    p.kw("at")?;
                    let offset = p.uint()?;
                    let apos = p.pos();
                    let access = match p.ident()?.as_str() {
                        "read" => Access::Read,
                        "write" => {
                            if p.is_kw("layered") {
                                p.bump();
                                Access::WriteLayered
                            } else {
                                Access::Write
                            }
                        }
                        other => return p.err(apos, format!("`{other}` is not an access; use read, write or write layered")),
                    };
                    fields.push(MembraneField { name, ty, offset, access, pos: lpos });
                }
                other => return p.err(lpos, format!("`{other}` cannot be in a membrane; use from or field")),
            }
            p.end_line()
        });
        Ok(Membrane { name, major, source, fields, pos })
    }

    fn data(&mut self) -> R<Data> {
        let pos = self.pos();
        self.kw("data")?;
        let name = self.at()?;
        self.p('=')?;
        let d = if self.is_kw("bytes") {
            self.bump();
            let hpos = self.pos();
            let hex = self.string()?;
            let clean: Vec<char> = hex.chars().filter(|c| *c != ' ').collect();
            if !clean.len().is_multiple_of(2) || !clean.iter().all(|c| c.is_ascii_hexdigit()) {
                return self.err(hpos, "bytes must be followed by an even number of hexadecimal digits");
            }
            let bytes = clean
                .chunks(2)
                .map(|p| u8::from_str_radix(&p.iter().collect::<String>(), 16).expect("checked just before that it is hexadecimal"))
                .collect();
            Data { name, bytes, text: false, pos }
        } else {
            let s = self.string()?;
            Data { name, bytes: s.into_bytes(), text: true, pos }
        };
        self.end_line()?;
        Ok(d)
    }

    fn extern_(&mut self) -> R<Extern> {
        let pos = self.pos();
        self.kw("extern")?;
        self.kw("func")?;
        let name = self.at()?;
        let params = self.mtypes()?;
        self.arrow()?;
        let rets = self.mtypes()?;
        self.end_line()?;
        Ok(Extern { name, params, rets, pos })
    }

    /// `step` 后面可选的用途和帧（13.1）：`step [call | branch | body | local] [frame S align A]`。
    fn step_spec(&mut self) -> R<FuncKind> {
        let purpose = match self.peek() {
            Tok::Ident(w) => match w.as_str() {
                "call" => Some(StepUse::Call),
                "branch" => Some(StepUse::Branch),
                "body" => Some(StepUse::Body),
                "local" => Some(StepUse::Local),
                _ => None,
            },
            _ => None,
        };
        if purpose.is_some() {
            self.bump();
        }
        let frame = if self.is_kw("frame") { Some(self.frame()?) } else { None };
        Ok(match (purpose, frame) {
            (None, None) => FuncKind::Step,
            (p, frame) => FuncKind::StepWith(StepSpec { purpose: p.unwrap_or(StepUse::Scope), frame }),
        })
    }

    /// 可选的最后一个值参数：`, v`。
    fn opt_value(&mut self) -> R<Option<Value>> {
        if self.eat(',') {
            Ok(Some(self.value()?))
        } else {
            Ok(None)
        }
    }

    fn frame(&mut self) -> R<Frame> {
        self.kw("frame")?;
        let size = self.uint()?;
        self.kw("align")?;
        let align = self.uint()?;
        Ok(Frame { size, align })
    }

    fn strand(&mut self) -> R<Strand> {
        let pos = self.pos();
        self.kw("strand")?;
        let mut s = Strand { name: self.string()?, version: self.version()?, pos, ..Strand::default() };
        let mut have_state = false;
        self.body(|p| {
            let lpos = p.pos();
            match p.ident()?.as_str() {
                "state" => {
                    p.kw("size")?;
                    let size = p.uint()?;
                    p.kw("align")?;
                    let align = p.uint()?;
                    if have_state {
                        p.diags.push(diag("X1011", lpos, "state is given twice"));
                    }
                    have_state = true;
                    s.state = Frame { size, align };
                }
                "need" => {
                    let key = p.ident()?;
                    let membrane = p.is_kw("membrane");
                    if membrane {
                        p.bump();
                    }
                    let target = p.string()?;
                    let major = p.version()?;
                    let optional = p.is_kw("optional");
                    if optional {
                        p.bump();
                    }
                    let many = p.eat_kw("many");
                    s.needs.push(Need { key, target, major, membrane, optional, many, pos: lpos });
                }
                "give" => {
                    let key = p.ident()?;
                    let iface = p.string()?;
                    let major = p.version()?;
                    let many = p.eat_kw("many");
                    s.gives.push(Give { key, iface, major, many, pos: lpos });
                }
                "weave" => {
                    let func = p.at()?;
                    let frame = p.frame()?;
                    if s.weave.is_some() {
                        p.diags.push(diag("X1011", lpos, "weave is given twice"));
                    } else {
                        s.weave = Some(Step { func, frame, pos: lpos });
                    }
                }
                "during" => {
                    let mut path = Vec::new();
                    while let Tok::Ident(k) = p.peek().clone() {
                        p.bump();
                        path.push(k);
                    }
                    if path.is_empty() {
                        return p.err_here("a dependency key");
                    }
                    let func = p.at()?;
                    let frame = p.frame()?;
                    s.durings.push(During { path, func, frame, pos: lpos });
                }
                "tool" => {
                    let name = p.ident()?;
                    let params = p.named_params()?;
                    p.arrow()?;
                    let ret = p.string()?;
                    let ipos = p.pos();
                    let imp = match p.ident()?.as_str() {
                        "entry" => ToolImpl::Entry(p.at()?),
                        "draft" => {
                            let draft = p.at()?;
                            p.kw("apply")?;
                            ToolImpl::Preview { draft, apply: p.at()? }
                        }
                        other => return p.err(ipos, format!("`{other}` is wrong here; after a tool write `entry @function` or `draft @function apply @function`")),
                    };
                    s.tools.push(Tool { name, params, ret, imp, pos: lpos });
                }
                "act" => {
                    let r = p.key_ref()?;
                    s.acts.push(r);
                }
                "write" => {
                    let r = p.key_ref()?;
                    s.writes.push(r);
                }
                "keep" => {
                    let name = p.ident()?;
                    let ty = p.string()?;
                    p.kw("at")?;
                    let at = p.uint()?;
                    p.kw("flag")?;
                    let flag = p.uint()?;
                    p.kw("shape")?;
                    let shape = p.string()?;
                    p.kw("out")?;
                    let out = p.at()?;
                    p.kw("in")?;
                    let inp = p.at()?;
                    s.keeps.push(Keep { name, ty, at, flag, shape, out, inp, pos: lpos });
                }
                "migrate" => {
                    let keep = p.ident()?;
                    p.kw("shape")?;
                    let shape = p.string()?;
                    let func = p.at()?;
                    s.migrates.push(Migrate { keep, shape, func, pos: lpos });
                }
                "field" => {
                    let name = p.ident()?;
                    let ty = p.string()?;
                    p.kw("at")?;
                    let at = p.uint()?;
                    s.fields.push(StateField { name, ty, at, pos: lpos });
                }
                "net" => {
                    let pattern = p.string()?;
                    s.nets.push(Net { pattern, pos: lpos });
                }
                "key" => {
                    let name = p.string()?;
                    s.keys.push(Key { name, pos: lpos });
                }
                "listen" => {
                    let addr = p.string()?;
                    let key = p.ident()?;
                    s.listens.push(Listen { addr, key, pos: lpos });
                }
                "stateless" => {
                    if s.stateless {
                        p.diags.push(diag("X1011", lpos, "stateless is given twice"));
                    }
                    s.stateless = true;
                }
                other => {
                    return p.err(lpos, format!("`{other}` cannot be in the strand header; use state, stateless, need, give, weave, during, tool, act, write, keep, migrate, field, net or listen"))
                }
            }
            p.end_line()
        });
        if !have_state {
            self.diags.push(diag("X1011", pos, "the strand header needs `state size ... align ...`"));
        }
        Ok(s)
    }

    // ------------------------------------------------------------ 函数

    fn func(&mut self) -> R<Func> {
        let pos = self.pos();
        self.kw("func")?;
        let name = self.at()?;
        let params = self.mtypes()?;
        self.arrow()?;
        let rets = self.mtypes()?;
        let mut kind = FuncKind::Local;
        if let Tok::Ident(k) = self.peek().clone() {
            let kpos = self.pos();
            self.bump();
            kind = match k.as_str() {
                "local" => FuncKind::Local,
                "entry" => FuncKind::Entry,
                "step" => self.step_spec()?,
                "branch" => FuncKind::Branch,
                "thunk" => FuncKind::Thunk,
                other => return self.err(kpos, format!("`{other}` is not a kind of function; use entry, step, branch or thunk")),
            };
        }
        let mut blocks: Vec<Block> = Vec::new();
        let mut open: Option<(Block, bool)> = None;
        // 上一个块标签有错：它下面的指令不再报"缺少块标签"。
        let mut lost = false;
        self.body(|p| {
            if p.is_label() {
                if let Some((b, done)) = open.take() {
                    blocks.push(p.close_block(b, done));
                }
                lost = true;
                let bpos = p.pos();
                let bname = p.ident()?;
                let mut params = Vec::new();
                if p.eat('(') && !p.eat(')') {
                    loop {
                        let v = p.value()?;
                        p.p(':')?;
                        let t = p.mtype()?;
                        params.push((v, t));
                        if p.eat(')') {
                            break;
                        }
                        p.p(',')?;
                    }
                }
                p.p(':')?;
                if !bname.starts_with(|c: char| c.is_ascii_lowercase()) || bname.contains('.') {
                    lost = true;
                    return p.err(bpos, format!("`{bname}` cannot be a block name: a block name is an identifier that starts with a lowercase letter and has no `.`"));
                }
                lost = false;
                open = Some((Block { name: bname, params, insts: Vec::new(), term: Term::Cancel, pos: bpos, term_pos: bpos }, false));
                return p.end_line();
            }
            let lpos = p.pos();
            let Some((b, done)) = open.as_mut() else {
                if lost {
                    // 块标签本身有错，已经报过了。
                    return Err(());
                }
                return p.err(lpos, "a block label is missing before the instruction (such as `b0(v0: ptr):`)");
            };
            if *done {
                p.diags.push(diag("X1007", lpos, format!("block `{}` has an instruction after its terminator", b.name)));
                return Err(());
            }
            match p.line()? {
                Line::Inst(i) => b.insts.push(i),
                Line::Term(t) => {
                    b.term = t;
                    b.term_pos = lpos;
                    *done = true;
                }
            }
            p.end_line()
        });
        if let Some((b, done)) = open.take() {
            blocks.push(self.close_block(b, done));
        }
        Ok(Func { name, params, rets, kind, blocks, pos })
    }

    fn close_block(&mut self, b: Block, done: bool) -> Block {
        if !done {
            self.diags.push(diag("X1007", b.pos, format!("block `{}` does not end with a terminator", b.name)));
        }
        b
    }

    /// 这一行是块标签：以名字开头、以 `:` 结尾。
    fn is_label(&self) -> bool {
        let Tok::Ident(s) = self.peek() else { return false };
        if as_value(s).is_some() {
            return false;
        }
        let mut k = 1;
        let mut last = Tok::Nl;
        loop {
            let t = self.peek_at(k);
            if matches!(t, Tok::Nl | Tok::Eof) {
                break;
            }
            last = t.clone();
            k += 1;
        }
        last == Tok::P(':')
    }

    fn line(&mut self) -> R<Line> {
        let pos = self.pos();
        let mut results = Vec::new();
        if matches!(self.peek(), Tok::Ident(s) if as_value(s).is_some()) {
            loop {
                results.push(self.value()?);
                if self.eat('=') {
                    break;
                }
                self.p(',')?;
            }
        }
        let opos = self.pos();
        let name = self.ident()?;
        if let Some(t) = self.term(&name)? {
            if !results.is_empty() {
                return self.err(pos, format!("terminator `{name}` has no result"));
            }
            return Ok(Line::Term(t));
        }
        let op = self.op(&name, opos)?;
        Ok(Line::Inst(Inst { results, op, pos }))
    }

    fn target(&mut self) -> R<Target> {
        let block = self.ident()?;
        let args = if *self.peek() == Tok::P('(') { self.values_in_parens()? } else { Vec::new() };
        Ok(Target { block, args })
    }

    fn term(&mut self, name: &str) -> R<Option<Term>> {
        Ok(Some(match name {
            "jump" => Term::Jump(self.target()?),
            "brif" => {
                let cond = self.value()?;
                self.p(',')?;
                let then = self.target()?;
                self.p(',')?;
                Term::Brif { cond, then, other: self.target()? }
            }
            "switch" => {
                let value = self.value()?;
                self.p(',')?;
                let default = self.target()?;
                self.p(',')?;
                self.p('[')?;
                let mut cases = Vec::new();
                if !self.eat(']') {
                    loop {
                        let n = self.int()?;
                        self.p(':')?;
                        cases.push((n, self.target()?));
                        if self.eat(']') {
                            break;
                        }
                        self.p(',')?;
                    }
                }
                Term::Switch { value, default, cases }
            }
            "return" => {
                let mut vs = Vec::new();
                if !matches!(self.peek(), Tok::Nl | Tok::Eof) {
                    loop {
                        vs.push(self.value()?);
                        if !self.eat(',') {
                            break;
                        }
                    }
                }
                Term::Return(vs)
            }
            "fail" => {
                let text = self.value()?;
                self.p(',')?;
                Term::Fail { text, len: self.value()? }
            }
            "cancel" => Term::Cancel,
            _ => return Ok(None),
        }))
    }

    fn comma_value(&mut self) -> R<Value> {
        self.p(',')?;
        self.value()
    }

    fn op(&mut self, name: &str, pos: Pos) -> R<Op> {
        if let Some(op) = lookup(BINARY, name) {
            let a = self.value()?;
            return Ok(Op::Binary { op, a, b: self.comma_value()? });
        }
        if let Some(op) = lookup(UNARY, name) {
            return Ok(Op::Unary { op, a: self.value()? });
        }
        if let Some(cond) = lookup(ICMP, name) {
            let a = self.value()?;
            return Ok(Op::Icmp { cond, a, b: self.comma_value()? });
        }
        if let Some(cond) = lookup(FCMP, name) {
            let a = self.value()?;
            return Ok(Op::Fcmp { cond, a, b: self.comma_value()? });
        }
        if let Some(rest) = name.strip_prefix("host.") {
            return self.host(rest, pos).map(Op::Host);
        }
        // 带类型后缀的指令：iconst.i64、load.i32、sext.i64 ……
        let (base, ty) = match name.rsplit_once('.') {
            Some((b, t)) if MType::from_name(t).is_some() => (b, MType::from_name(t)),
            _ => (name, None),
        };
        let need_ty = |p: &mut Self| -> R<MType> {
            match ty {
                Some(t) => Ok(t),
                None => p.err(pos, format!("`{base}` needs a type suffix, such as `{base}.i64`")),
            }
        };
        let no_ty = |p: &mut Self| -> R<()> {
            if ty.is_some() {
                p.err(pos, format!("`{base}` has no type suffix"))
            } else {
                Ok(())
            }
        };
        if let Some(op) = lookup(CONVERT, base) {
            let to = need_ty(self)?;
            return Ok(Op::Convert { op, to, a: self.value()? });
        }
        match base {
            "iconst" => {
                let ty = need_ty(self)?;
                Ok(Op::Iconst { ty, value: self.int()? })
            }
            "fconst" => {
                let ty = need_ty(self)?;
                let vpos = self.pos();
                let neg = self.eat('-');
                let v = match self.peek().clone() {
                    Tok::Num(s) => {
                        self.bump();
                        match s.replace('_', "").parse::<f64>() {
                            Ok(v) => v,
                            Err(_) => return self.err(vpos, format!("`{s}` is not a float")),
                        }
                    }
                    Tok::Ident(s) if s == "inf" => {
                        self.bump();
                        f64::INFINITY
                    }
                    Tok::Ident(s) if s == "nan" && !neg => {
                        self.bump();
                        f64::NAN
                    }
                    _ => return self.err_here("a float"),
                };
                Ok(Op::Fconst { ty, value: if neg { -v } else { v } })
            }
            "null" => {
                no_ty(self)?;
                Ok(Op::Null)
            }
            "data" => {
                no_ty(self)?;
                Ok(Op::Data(self.at()?))
            }
            "func" => {
                no_ty(self)?;
                Ok(Op::Func(self.at()?))
            }
            "slot" => {
                no_ty(self)?;
                let size = self.uint()?;
                self.p(',')?;
                Ok(Op::Slot { size, align: self.uint()? })
            }
            "at" => {
                no_ty(self)?;
                let mut small = || -> R<u32> {
                    let pos = self.pos();
                    let n = self.uint()?;
                    u32::try_from(n).or_else(|_| self.err(pos, format!("{n} is too large")))
                };
                let file = small()?;
                Ok(Op::At { file, line: small()? })
            }
            "select" => {
                no_ty(self)?;
                let cond = self.value()?;
                let a = self.comma_value()?;
                Ok(Op::Select { cond, a, b: self.comma_value()? })
            }
            "load" => {
                let ty = need_ty(self)?;
                let ptr = self.value()?;
                self.p(',')?;
                Ok(Op::Load { ty, ptr, offset: self.offset()? })
            }
            "store" => {
                no_ty(self)?;
                let value = self.value()?;
                let ptr = self.comma_value()?;
                self.p(',')?;
                Ok(Op::Store { value, ptr, offset: self.offset()? })
            }
            "memcpy" | "memset" | "memcmp" => {
                no_ty(self)?;
                let a = self.value()?;
                let b = self.comma_value()?;
                let c = self.comma_value()?;
                Ok(match base {
                    "memcpy" => Op::Memcpy { dst: a, src: b, len: c },
                    "memset" => Op::Memset { dst: a, byte: b, len: c },
                    _ => Op::Memcmp { a, b, len: c },
                })
            }
            "call" => {
                no_ty(self)?;
                let func = self.at()?;
                Ok(Op::Call { func, args: self.values_in_parens()? })
            }
            "call_ptr" => {
                no_ty(self)?;
                let params = self.mtypes()?;
                self.arrow()?;
                let rets = self.mtypes()?;
                let callee = self.value()?;
                Ok(Op::CallPtr { params, rets, callee, args: self.values_in_parens()? })
            }
            _ => self.err(pos, format!("unknown instruction `{name}`")),
        }
    }

    fn offset(&mut self) -> R<i64> {
        let pos = self.pos();
        let v = self.int()?;
        i64::try_from(v).map_err(|_| self.diags.push(diag("X1012", pos, format!("offset {v} does not fit in i64"))))
    }

    fn host(&mut self, name: &str, pos: Pos) -> R<Host> {
        Ok(match name {
            "state" => Host::State,
            "owner_strand" => Host::OwnerStrand,
            "owner_call" => Host::OwnerCall,
            "owner_new" => Host::OwnerNew,
            "owner_enter" => Host::OwnerEnter,
            "owner_undo" => Host::OwnerUndo,
            "fresh" => Host::Fresh,
            "trial" => Host::Trial,
            "hold" => Host::Hold,
            "hold_end" => Host::HoldEnd,
            "many" => Host::Many { key: self.ident()? },
            "many_next" => Host::ManyNext,
            "many_end" => Host::ManyEnd,
            "many_call" => {
                let target = self.key_ref()?;
                let who = self.comma_value()?;
                let args = self.comma_value()?;
                let ret = self.comma_value()?;
                Host::ManyCall { target, who, args, ret, cell: self.opt_value()? }
            }
            "now" => Host::Now,
            "mono" => Host::Mono,
            "owner_free" => Host::OwnerFree { owner: self.value()? },
            "owner_next" => Host::OwnerNext { owner: self.value()? },
            "owner_leave" => Host::OwnerLeave { owner: self.value()? },
            "owner_keep" => {
                let owner = self.value()?;
                let ptr = self.comma_value()?;
                Host::OwnerKeep { owner, ptr, len: self.comma_value()? }
            }
            "alloc" => {
                let owner = self.value()?;
                let size = self.comma_value()?;
                Host::Alloc { owner, size, align: self.comma_value()? }
            }
            "free" => {
                let owner = self.value()?;
                Host::Free { owner, ptr: self.comma_value()? }
            }
            "log" | "report" => {
                let text = self.value()?;
                let len = self.comma_value()?;
                if name == "log" {
                    Host::Log { text, len }
                } else {
                    Host::Report { text, len }
                }
            }
            "reweave" => {
                let path = self.value()?;
                let len = self.comma_value()?;
                Host::Reweave { path, len, why: self.comma_value()? }
            }
            "reweave_error" => Host::ReweaveError { why: self.value()? },
            "replace" => {
                self.p('[')?;
                let mut keys = vec![self.ident()?];
                while self.eat(',') {
                    keys.push(self.ident()?);
                }
                self.p(']')?;
                let paths = self.comma_value()?;
                let out = self.comma_value()?;
                Host::Replace { keys, paths, out, cell: self.comma_value()? }
            }
            "plug" => {
                self.p('[')?;
                let mut inserts = Vec::new();
                loop {
                    let pos = self.pos();
                    inserts.push(match self.ident()?.as_str() {
                        "insert" => true,
                        "retire" => false,
                        other => return self.err(pos, format!("`host.plug` can only contain `insert` and `retire`, not `{other}` (7.8)")),
                    });
                    if !self.eat(',') {
                        break;
                    }
                }
                self.p(']')?;
                let texts = self.comma_value()?;
                let out = self.comma_value()?;
                Host::Plug { inserts, texts, out, cell: self.comma_value()? }
            }
            "inserted" => Host::Inserted,
            "provide" => {
                let key = self.ident()?;
                Host::Provide { key, value: self.comma_value()? }
            }
            "call" | "act" => {
                let target = self.key_ref()?;
                let args = self.comma_value()?;
                let ret = self.comma_value()?;
                let cell = self.opt_value()?;
                if name == "call" {
                    Host::Call { target, args, ret, cell }
                } else {
                    Host::Act { target, args, ret, cell }
                }
            }
            "undo" | "after_quiet" => {
                let func = self.value()?;
                let env = self.comma_value()?;
                if name == "undo" {
                    Host::Undo { func, env }
                } else {
                    Host::AfterQuiet { func, env }
                }
            }
            "trial_ok" => Host::TrialOk { mark: self.value()? },
            "trial_undo" => {
                let mark = self.value()?;
                Host::TrialUndo { mark, cell: self.opt_value()? }
            }
            "together" | "pay" => {
                let a = self.value()?;
                let b = self.comma_value()?;
                let func = self.comma_value()?;
                let env = self.comma_value()?;
                if name == "together" {
                    let wait = match self.opt_value()? {
                        Some(snap) => Some((snap, self.comma_value()?)),
                        None => None,
                    };
                    Host::Together { count: a, limit: b, func, env, wait }
                } else {
                    Host::Pay { tokens: a, nanos: b, func, env, cell: self.opt_value()? }
                }
            }
            "sleep" => {
                let nanos = self.value()?;
                Host::Sleep { nanos, cell: self.opt_value()? }
            }
            "timer" => Host::Timer { nanos: self.value()? },
            "weave" => {
                let target = self.ident()?;
                let key = if self.is_kw("as") {
                    self.bump();
                    Some(self.ident()?)
                } else {
                    None
                };
                let out = self.comma_value()?;
                Host::TestWeave { target, key, out, cell: self.opt_value()? }
            }
            "remove" => {
                let handle = self.value()?;
                Host::TestRemove { handle, cell: self.opt_value()? }
            }
            "tool" => {
                let target = self.key_ref()?;
                let handle = self.comma_value()?;
                let args = self.comma_value()?;
                let ret = self.comma_value()?;
                Host::TestTool { target, handle, args, ret, cell: self.opt_value()? }
            }
            "draft" => {
                let target = self.key_ref()?;
                let handle = self.comma_value()?;
                let args = self.comma_value()?;
                let ret = self.comma_value()?;
                let id = self.comma_value()?;
                Host::TestDraft { target, handle, args, ret, id, cell: self.opt_value()? }
            }
            "approve" => {
                let id = self.value()?;
                let ret = self.comma_value()?;
                Host::TestApprove { id, ret, cell: self.opt_value()? }
            }
            "serve" => {
                let rpos = self.pos();
                let s = self.ident()?;
                let parts: Vec<&str> = s.split('.').collect();
                let [t, k, m] = parts[..] else { return self.err(rpos, format!("write `{s}` as `tN.key.member`")) };
                if t.is_empty() || k.is_empty() || m.is_empty() {
                    return self.err(rpos, format!("write `{s}` as `tN.key.member`"));
                }
                let (target, key, member) = (t.to_string(), k.to_string(), m.to_string());
                let handle = self.comma_value()?;
                let args = self.comma_value()?;
                let ret = self.comma_value()?;
                Host::TestServe { target, key, member, handle, args, ret, cell: self.opt_value()? }
            }
            "tool_json" => {
                let handle = self.value()?;
                let name = self.comma_value()?;
                let args = self.comma_value()?;
                let ret = self.comma_value()?;
                Host::TestToolJson { handle, name, args, ret, cell: self.opt_value()? }
            }
            "expect_fail" => {
                let id = self.uint()?;
                Host::ExpectFail { id, vals: self.comma_value()? }
            }
            "field_wait" => {
                let target = self.key_ref()?;
                let old = self.comma_value()?;
                let nanos = self.comma_value()?;
                let dst = self.comma_value()?;
                Host::FieldWait { target, old, nanos, dst, cell: self.opt_value()? }
            }
            "field_read" | "field_write" => {
                let target = self.key_ref()?;
                let v = self.comma_value()?;
                if name == "field_read" {
                    Host::FieldRead { target, dst: v }
                } else {
                    Host::FieldWrite { target, src: v }
                }
            }
            _ => return self.err(pos, format!("unknown host operation `host.{name}`")),
        })
    }
}

enum Line {
    Inst(Inst),
    Term(Term),
}

fn as_value(s: &str) -> Option<Value> {
    let d = s.strip_prefix('v')?;
    if d.is_empty() || !d.chars().all(|c| c.is_ascii_digit()) || (d.len() > 1 && d.starts_with('0')) {
        return None;
    }
    d.parse::<u32>().ok().map(Value)
}
