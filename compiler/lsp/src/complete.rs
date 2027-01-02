//! 补全和参数提示。
//!
//! 光标处的代码多半还不完整。做法：在光标处插一个占位名字，再按几种办法把这一行补成能分析的样子，
//! 用第一种能分析到占位名字的；占位名字在语法树里的位置，就说明了这里该写什么。

use x_sema::load::FileId;
use x_sema::resolve::{file_uses, Def, DefKind};
use x_sema::ty::{prelude_err, Ty};
use x_sema::{prelude, stdlib};
use x_syntax::ast::*;
use x_syntax::lexer::lex;
use x_syntax::token::{Kw, StrPart, Tok, Token, P};

use crate::index::{members, Spot, Sym, Want, MARK};
use crate::show::{Kind, View};
use crate::text::is_word;

pub struct Item {
    pub label: String,
    pub kind: Kind,
    pub detail: String,
    pub doc: String,
    /// 插入的文字；和 `label` 相同时为 `None`。
    pub insert: Option<String>,
    /// 排在第几组，小的在前。
    pub group: u8,
    /// 选中时在文件开头加上的 `use`。
    pub import: Option<String>,
}

/// 光标在哪种 `{ }` 里。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Top,
    Strand,
    Interface,
    Membrane,
    /// 记录、选择的声明。
    Data,
    /// `match` 的各个分支。
    Match,
    /// 记录字面量。
    Literal,
    Act,
    /// `reweave` 的大括号里。
    Reweave,
    Body,
}

/// 光标前面的情形，只看词法。
pub struct Before {
    pub place: Place,
    /// 光标在注释、字符串里，不补全。
    pub quiet: bool,
    /// 光标前面（不算正在写的词）是一行的开头。
    pub line_start: bool,
    condition: bool,
    /// 还没有闭合的括号，从外到内。
    open: Vec<Open>,
}

struct Open {
    p: P,
    /// 在光标这一行打开的。
    here: bool,
    /// 所在行的缩进。
    indent: usize,
    place: Place,
}

impl Open {
    fn close(&self) -> &'static str {
        match self.p {
            P::LParen => ")",
            P::LBracket => "]",
            _ => "}",
        }
    }

    /// 能不换行就闭合：圆括号、方括号和记录字面量。
    fn inline(&self) -> bool {
        self.p != P::LBrace || self.here && self.place == Place::Literal
    }
}

pub fn before(text: &str, at: usize) -> Before {
    let lexed = lex(text);
    let mut quiet = false;
    for c in &lexed.comments {
        let a = text_offset(text, c.line, c.col);
        quiet |= a < at && at <= a + c.text.chars().count();
    }
    let toks: Vec<&Token> = lexed.toks_before(at);
    for t in &lexed.tokens {
        if t.start < at && at < t.end || matches!(t.tok, Tok::Doc(_)) && t.start < at && at <= t.end {
            quiet |= match &t.tok {
                Tok::Doc(_) | Tok::Char(_) | Tok::MStr(_) => true,
                Tok::Str(parts) => !parts.iter().any(|p| match p {
                    StrPart::Interp { src, line, col } => {
                        let a = text_offset(text, *line, *col);
                        a <= at && at <= a + src.chars().count()
                    }
                    StrPart::Lit(_) => false,
                }),
                _ => false,
            };
        }
    }
    let cur_line = text.chars().take(at).filter(|c| *c == '\n').count() as u32 + 1;
    let mut open: Vec<Open> = Vec::new();
    // 这一行（逻辑行）的第一个关键字，`pub` 不算。
    let mut head: Option<Kw> = None;
    let mut fresh = true;
    let mut indent = 0;
    for (k, t) in toks.iter().enumerate() {
        if t.first_on_line {
            indent = t.indent as usize;
        }
        match &t.tok {
            Tok::NL => {
                fresh = true;
                head = None;
                continue;
            }
            Tok::Doc(_) | Tok::Kw(Kw::Pub) => continue,
            Tok::P(p @ (P::LBrace | P::LParen | P::LBracket)) => {
                let place = match (p, head) {
                    (P::LBrace, Some(Kw::Strand)) => Place::Strand,
                    (P::LBrace, Some(Kw::Interface)) => Place::Interface,
                    (P::LBrace, Some(Kw::Membrane)) => Place::Membrane,
                    (P::LBrace, Some(Kw::Record | Kw::Choice)) => Place::Data,
                    (P::LBrace, Some(Kw::Act)) => Place::Act,
                    (P::LBrace, _) => {
                        let line = toks[..k].iter().rev().take_while(|t| t.tok != Tok::NL && t.tok != Tok::P(P::LBrace));
                        let last = toks[..k].last().map(|t| &t.tok);
                        if last == Some(&Tok::Kw(Kw::Reweave)) {
                            Place::Reweave
                        } else if line.clone().any(|t| t.tok == Tok::Kw(Kw::Match)) && last != Some(&Tok::P(P::FatArrow)) {
                            Place::Match
                        } else if matches!(last, Some(Tok::Ident(n)) if n.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
                            && !matches!(head, Some(Kw::Fn | Kw::Tool | Kw::If | Kw::While | Kw::For))
                        {
                            Place::Literal
                        } else {
                            Place::Body
                        }
                    }
                    _ => open.last().map_or(Place::Top, |o| o.place),
                };
                open.push(Open { p: *p, here: t.line == cur_line, indent, place });
                fresh = *p == P::LBrace;
                if fresh {
                    head = None;
                }
                continue;
            }
            Tok::P(P::RBrace | P::RParen | P::RBracket) => {
                open.pop();
            }
            Tok::Kw(w) if fresh => head = Some(*w),
            _ => {}
        }
        fresh = false;
    }
    let place = open.last().map_or(Place::Top, |o| o.place);
    let line_start = toks.last().is_none_or(|t| matches!(t.tok, Tok::NL | Tok::Doc(_) | Tok::P(P::LBrace | P::FatArrow) | Tok::Kw(Kw::Pub)));
    let condition = toks.last().is_some_and(|t| matches!(t.tok, Tok::Kw(Kw::If | Kw::While)));
    Before { place, quiet, line_start, condition, open }
}

trait ToksBefore {
    fn toks_before(&self, at: usize) -> Vec<&Token>;
}

impl ToksBefore for x_syntax::lexer::Lexed {
    /// 光标前面的词法单元，不含正在写的这个词。
    fn toks_before(&self, at: usize) -> Vec<&Token> {
        self.tokens
            .iter()
            .take_while(|t| t.start < at || t.tok == Tok::NL && t.start <= at)
            .filter(|t| !(t.end >= at && matches!(t.tok, Tok::Ident(_) | Tok::Kw(_))) && t.tok != Tok::Eof)
            .collect()
    }
}

fn text_offset(text: &str, line: u32, col: u32) -> usize {
    let mut left = line - 1;
    let mut n = 0;
    for c in text.chars() {
        if left == 0 {
            break;
        }
        n += 1;
        left -= u32::from(c == '\n');
    }
    n + col as usize - 1
}

/// 把光标处补成能分析的样子，返回第一种语法树里留有占位名字的写法。
pub fn patched(text: &str, at: usize, test: bool, b: &Before) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let head: String = chars[..at].iter().collect();
    let mut rest = at;
    while rest < chars.len() && is_word(chars[rest]) {
        rest += 1;
    }
    let mut eol = rest;
    while eol < chars.len() && chars[eol] != '\n' {
        eol += 1;
    }
    let after: String = chars[rest..].iter().collect();
    let below: String = chars[eol..].iter().collect();
    let row: String = head.rsplit('\n').next().unwrap_or("").chars().take_while(|c| *c == ' ').collect();
    // 光标这一行里打开、还没有闭合的括号。
    let here: String = b.open.iter().rev().take_while(|o| o.here && o.inline()).map(Open::close).collect();
    let body = format!(" {{\n{row}}}");
    let mut tails: Vec<&str> = vec!["", &body, ": 0", " => 0", "@1", " = 0", " with 0"];
    match b.place {
        Place::Literal => tails.swap(0, 2),
        Place::Match if b.line_start => tails.swap(0, 3),
        _ => {}
    }
    let mut all: Vec<String> = Vec::new();
    for t in &tails {
        all.push(format!("{head}{MARK}{t}{after}"));
    }
    for t in &tails {
        all.push(format!("{head}{MARK}{t}{here}{below}"));
        all.push(format!("{head}{MARK}{here}{t}{below}"));
    }
    // 后面全部不要，把打开的括号都补上。
    let mut end = String::new();
    for o in b.open.iter().rev() {
        if !o.inline() {
            end.push('\n');
            end.push_str(&" ".repeat(o.indent));
        }
        end.push_str(o.close());
    }
    for t in &tails {
        all.push(format!("{head}{MARK}{t}{end}\n"));
        all.push(format!("{head}{MARK}{here}{t}{}\n", end.strip_prefix(&here).unwrap_or(&end)));
    }
    let mut tried: Vec<String> = Vec::new();
    for c in all {
        if tried.contains(&c) {
            continue;
        }
        if let Some(ast) = x_syntax::parse_source_as(&c, test).file {
            if format!("{ast:?}").contains(MARK) {
                return Some(c);
            }
        }
        tried.push(c);
    }
    None
}

const TOP: &[&str] = &["use", "pub", "record", "choice", "distinct", "interface", "membrane", "strand", "fn", "act", "const"];
const STRAND: &[&str] = &["need", "give", "keep", "var", "const", "weave", "during", "fn", "act", "tool", "migrate"];
const STMT: &[&str] = &[
    "const", "var", "set", "if", "for", "while", "match", "return", "break", "continue", "trial", "hold", "during", "reweave", "provide", "wait", "fire",
    "do", "pay", "together", "draft", "apply", "require",
];
const EXPR: &[&str] = &["if", "match", "not", "true", "false", "self", "do", "pay", "wait", "together", "reweave"];
const AFTER: &[&str] = &["and", "or", "in", "else", "within", "undo", "after", "compensate", "otherwise", "uses", "commutes", "optional", "as", "from"];

fn keywords(b: &Before, test: bool) -> Vec<&'static str> {
    if b.condition {
        return [EXPR, &["const"]].concat();
    }
    if !b.line_start {
        return match b.place {
            // 引号里的多是上下文词（grammar.md 2.4），只在特定的位置有含义。
            Place::Top => [AFTER, &["remote", "resource", "len"]].concat(),
            Place::Strand => [AFTER, &["many", "len"]].concat(),
            Place::Interface | Place::Data => [AFTER, &["len"]].concat(),
            Place::Membrane => vec!["shared", "at", "read", "write", "layered"],
            Place::Reweave => vec!["self", "with"],
            _ => [EXPR, AFTER, &["limit", "quiet", "len"]].concat(),
        };
    }
    match b.place {
        Place::Top => {
            let mut v = TOP.to_vec();
            if test {
                v.push("test");
            }
            v
        }
        Place::Strand => STRAND.to_vec(),
        Place::Interface => vec!["fn", "act"],
        Place::Membrane => vec!["field", "from"],
        Place::Act => vec!["forward", "backward"],
        Place::Reweave => vec!["replace", "insert", "retire"],
        Place::Data | Place::Match | Place::Literal => Vec::new(),
        Place::Body => {
            let mut v = [STMT, &["resource"]].concat();
            if test {
                v.extend(["expect", "weave"]);
            }
            v
        }
    }
}

fn keyword_items(b: &Before, test: bool) -> Vec<Item> {
    keywords(b, test)
        .into_iter()
        .map(|k| Item { label: k.into(), kind: Kind::Keyword, detail: String::new(), doc: String::new(), insert: None, group: 6, import: None })
        .collect()
}

/// 只靠词法能给出的补全：关键字。
pub fn fallback(b: &Before, test: bool) -> Vec<Item> {
    if b.quiet {
        return Vec::new();
    }
    keyword_items(b, test)
}

/// 光标处的补全。
pub fn items(v: &View, f: FileId, spot: &Spot, b: &Before) -> Vec<Item> {
    let test = v.p.world.files[f].test;
    let mut g = Gen { v, f, test, out: Vec::new() };
    let m = v.p.world.files[f].module;
    match &spot.want {
        Want::NewName => {}
        Want::Member(base) => {
            for (n, s) in members(&v.p, base, m) {
                g.sym(&n, &s, 1);
            }
            if let crate::index::Base::Type(file, item) = base {
                if let Some(ItemKind::Choice(c)) = v.item(*file, *item).map(|x| &x.kind) {
                    if c.generics.is_empty() && c.variants.iter().all(|x| x.fields.is_none()) && !g.out.iter().any(|x| x.label == "all") {
                        g.plain("all", Kind::Function, &format!("fn {}.all() -> List[{}]", c.name.name, c.name.name), 1);
                    }
                }
            }
        }
        Want::Bound => {
            for (n, d) in crate::show::BOUNDS {
                g.plain(n, Kind::Interface, d, 1);
            }
        }
        Want::Key(names) => {
            for n in names {
                g.plain(n, Kind::Variable, "", 1);
            }
        }
        Want::Use(done) => g.modules(done),
        Want::RecField { file, item, given, literal } => {
            if let Some(ItemKind::Record(r)) = v.item(*file, *item).map(|x| &x.kind) {
                for (k, x) in r.fields.iter().enumerate().filter(|(_, x)| x.visible(v.p.world.files[*file].module == m) && !given.contains(&x.name.name)) {
                    let group = if *literal && x.default.is_some() { 2 } else { 1 };
                    g.sym(&x.name.name, &Sym::Field(*file, *item, k), group);
                    g.insert(format!("{}: ", x.name.name));
                }
            }
        }
        Want::Pattern(t) => g.patterns(t),
        Want::Type => {
            for n in &spot.generics {
                g.plain(n, Kind::TypeParameter, "type parameter", 1);
            }
            g.defs(|d| matches!(d.kind, DefKind::Record | DefKind::Choice | DefKind::Distinct) || test && d.kind == DefKind::Strand);
            g.uses();
            for n in prelude::TYPES {
                g.sym(n, &Sym::Prelude(n.to_string()), 4);
            }
        }
        Want::Iface => {
            g.ifaces(m, false);
            g.uses();
        }
        Want::TypeIn(m, true) => g.ifaces(*m, true),
        Want::TypeIn(m, false) => {
            for (n, s) in members(&v.p, &crate::index::Base::Module(*m), v.p.world.files[f].module) {
                let ok = match s {
                    Sym::Item(f, i) => matches!(v.item(f, i).map(|x| &x.kind), Some(ItemKind::Record(_) | ItemKind::Choice(_) | ItemKind::Distinct(_))),
                    _ => false,
                };
                if ok {
                    g.sym(&n, &s, 1);
                }
            }
        }
        Want::Expr => {
            // 参数多于一个时要写名字（grammar.md 6.5）。
            if let Some(c) = spot.calls.last().filter(|c| c.at_name.as_ref().is_none_or(|n| n.ends_with(MARK))) {
                if let Some((pf, ps)) = crate::index::params(&v.p, &c.callee).filter(|(_, ps)| ps.len() > 1) {
                    for p in ps.iter().filter(|p| !c.given.contains(&p.name.name)) {
                        g.sym(&p.name.name, &Sym::Local(pf, p.name.pos), 0);
                        g.insert(format!("{}: ", p.name.name));
                    }
                }
                if let Sym::Builtin(t, m) = &c.callee {
                    let ps = x_sema::builtin::method(t, m, None).map_or(Vec::new(), |s| s.params);
                    for (n, t) in ps.iter().filter(|(n, _)| ps.len() > 1 && !c.given.iter().any(|x| x == n)) {
                        g.sym(n, &Sym::Part(n.to_string(), t.clone()), 0);
                        g.insert(format!("{n}: "));
                    }
                }
            }
            for l in &spot.locals {
                let detail = if l.ty == Ty::Unknown { l.what.to_string() } else { l.ty.to_string() };
                g.plain(&l.name, Kind::Variable, &detail, 1);
            }
            if let Some(i) = spot.strand {
                for (n, s) in members(&v.p, &crate::index::Base::Me(f, i), m) {
                    g.sym(&n, &s, 2);
                }
            }
            for n in &spot.generics {
                g.plain(n, Kind::TypeParameter, "type parameter", 3);
            }
            g.defs(|d| !matches!(d.kind, DefKind::Interface | DefKind::Membrane | DefKind::Strand));
            g.uses();
            for n in prelude::VALUES.iter().chain(prelude::TYPES) {
                g.sym(n, &Sym::Prelude(n.to_string()), 5);
            }
            g.unused_modules();
            g.out.extend(keyword_items(b, test));
        }
    }
    let mut seen = std::collections::HashSet::new();
    g.out.retain(|i| seen.insert((i.label.clone(), i.import.is_some())));
    g.out
}

struct Gen<'a> {
    v: &'a View,
    f: FileId,
    test: bool,
    out: Vec<Item>,
}

impl Gen<'_> {
    fn plain(&mut self, n: &str, kind: Kind, detail: &str, group: u8) {
        self.out.push(Item { label: n.into(), kind, detail: detail.into(), doc: String::new(), insert: None, group, import: None });
    }

    fn sym(&mut self, n: &str, s: &Sym, group: u8) {
        let Some(d) = self.v.describe(s, None) else { return };
        let first = d.code.lines().next().unwrap_or("").trim_end_matches('{').trim_end();
        let detail = if d.code.lines().count() > 1 && d.params.is_some() { d.code.split_whitespace().collect::<Vec<_>>().join(" ") } else { first.to_string() };
        self.out.push(Item { label: n.into(), kind: d.kind, detail, doc: d.doc.join("\n"), insert: None, group, import: None });
    }

    /// 改掉刚加的那一项插入的文字。
    fn insert(&mut self, s: String) {
        if let Some(i) = self.out.last_mut() {
            i.insert = Some(s);
        }
    }

    fn defs(&mut self, ok: impl Fn(&Def) -> bool) {
        let m = self.v.p.world.files[self.f].module;
        let Some(t) = self.v.p.tables[m].as_ref() else { return };
        let mut ds: Vec<_> = t.defs.iter().filter(|(n, d)| (!d.test_only || self.test) && ok(d) && !n.ends_with(MARK)).collect();
        ds.sort_by_key(|(n, _)| n.as_str());
        for (n, d) in ds {
            self.sym(n, &Sym::Item(d.file, d.item), 3);
        }
    }

    /// 本文件用 `use` 引入的模块。
    fn uses(&mut self) {
        let mut us: Vec<_> = file_uses(&self.v.p.world, self.f).into_iter().collect();
        us.sort_by(|a, b| a.0.cmp(&b.0));
        for (n, m) in us {
            self.sym(&n, &Sym::Module(m), 4);
        }
    }

    /// 模块里的接口和膜，连版本号一起插入。
    fn ifaces(&mut self, m: usize, only_pub: bool) {
        let Some(t) = self.v.p.tables.get(m).and_then(|t| t.as_ref()) else { return };
        let mut ds: Vec<_> = t.defs.iter().filter(|(_, d)| !only_pub || d.public).collect();
        ds.sort_by_key(|(n, _)| n.as_str());
        for (n, d) in ds {
            let major = match self.v.item(d.file, d.item).map(|x| &x.kind) {
                Some(ItemKind::Interface(x)) => x.version,
                Some(ItemKind::Membrane(x)) => x.version,
                _ => continue,
            };
            self.sym(n, &Sym::Item(d.file, d.item), 1);
            self.insert(format!("{n}@{major}"));
        }
    }

    fn patterns(&mut self, t: &Ty) {
        let members = if let Ty::Union(ts) = t { ts.as_slice() } else { std::slice::from_ref(t) };
        // 几种错误有同名的分支时要写出类型（types.md 6.4）。
        let names: Vec<&str> = members.iter().filter_map(|m| self.v.choice(m)).flat_map(|(_, _, c)| c.variants.iter().map(|x| x.name.name.as_str())).collect();
        let twice: Vec<String> = names.iter().filter(|n| names.iter().filter(|m| m == n).count() > 1).map(|n| n.to_string()).collect();
        for m in members {
            self.branches(m, &twice);
        }
        self.plain("_", Kind::Keyword, "all other cases", 5);
    }

    fn branches(&mut self, t: &Ty, twice: &[String]) {
        let with = |n: &str, args: &[String]| if args.is_empty() { n.to_string() } else { format!("{n}({})", args.join(", ")) };
        match t {
            Ty::Opt(_) | Ty::Res(..) => {
                let names: &[(&str, &[String])] =
                    if matches!(t, Ty::Opt(_)) { &[("some", &["value".into()]), ("none", &[])] } else { &[("ok", &["value".into()]), ("err", &["e".into()])] };
                for (n, a) in names {
                    self.sym(n, &Sym::Prelude(n.to_string()), 1);
                    self.insert(with(n, a));
                }
            }
            Ty::Bool => {
                self.plain("true", Kind::Keyword, "", 1);
                self.plain("false", Kind::Keyword, "", 1);
            }
            _ if prelude_err(t).is_some() => {
                let n = prelude_err(t).unwrap_or_default();
                self.sym(n, &Sym::Prelude(n.to_string()), 1);
            }
            _ => {
                if let Some((f, i, c)) = self.v.choice(t) {
                    let files = &self.v.p.world.files;
                    let (own, of) = (files[self.f].module, files[f].module);
                    let module = &self.v.p.world.modules[of].name;
                    let ty = if own == of { c.name.name.clone() } else { format!("{}.{}", module.rsplit('.').next().unwrap_or(module), c.name.name) };
                    for (k, x) in c.variants.iter().enumerate() {
                        let args: Vec<String> = x.fields.iter().flatten().map(|p| p.name.name.clone()).collect();
                        let n = if twice.contains(&x.name.name) { format!("{ty}.{}", x.name.name) } else { x.name.name.clone() };
                        self.sym(&n, &Sym::Variant(f, i, k), 1);
                        self.insert(with(&n, &args));
                    }
                }
            }
        }
    }

    /// `use` 后面的下一段。
    fn modules(&mut self, done: &[String]) {
        let mut names: Vec<String> = self.all_modules();
        let prefix = done.iter().map(|d| format!("{d}.")).collect::<String>();
        names.retain(|n| n.starts_with(&prefix));
        let mut next: Vec<String> = names.iter().filter_map(|n| n[prefix.len()..].split('.').next()).filter(|n| !n.is_empty()).map(str::to_string).collect();
        next.sort();
        next.dedup();
        for n in next {
            self.plain(&n, Kind::Module, &format!("{prefix}{n}"), 1);
        }
    }

    /// 这个文件能 `use` 的全部模块的全名。
    fn all_modules(&self) -> Vec<String> {
        let w = &self.v.p.world;
        let own = w.files[self.f].module;
        let mut out: Vec<String> = stdlib::SOURCES.iter().filter(|(n, _)| *n != "testing" || self.test).map(|(n, _)| format!("std.{n}")).collect();
        if let Some(p) = w.modules[own].pkg {
            let pk = &w.packages[p];
            for q in std::iter::once(p).chain(pk.deps.iter().map(|d| d.pkg)) {
                out.extend(w.packages[q].modules.values().filter(|m| **m != own).map(|m| w.modules[*m].name.clone()));
            }
        }
        out.sort();
        out
    }

    /// 还没有 `use` 的模块：选中时顺便加上。
    fn unused_modules(&mut self) {
        let used: Vec<String> = file_uses(&self.v.p.world, self.f).into_keys().collect();
        for full in self.all_modules() {
            let n = full.rsplit('.').next().unwrap_or(&full).to_string();
            if used.contains(&n) {
                continue;
            }
            self.out.push(Item { label: n, kind: Kind::Module, detail: format!("use {full}"), doc: String::new(), insert: None, group: 7, import: Some(full) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 关键字改了以后，补全和语法高亮不能漏改。
    #[test]
    fn keyword_lists_are_current() {
        for k in [TOP, STRAND, STMT, EXPR, AFTER].concat() {
            assert!(Kw::from_str(k).is_some(), "`{k}` 已经不是关键字");
        }
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../editors/vscode/syntaxes/x.tmLanguage.json");
        let grammar: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let words = grammar["repository"]["keywords"].to_string();
        for k in Kw::ALL {
            let listed = words.split(|c: char| !is_word(c)).any(|w| w == *k || w.strip_prefix('b') == Some(k));
            assert!(listed, "语法高亮里没有 `{k}`");
        }
    }
}
