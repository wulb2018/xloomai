//! 语法分析：声明与语句（spec/grammar.md 第 5、6、7 节）。表达式在 `expr.rs`。
//!
//! 出错时记一条诊断，跳到当前层的下一行继续分析，尽量一次报出多个独立的错误。

use crate::ast::*;
use crate::diag::{Diag, Fix};
use crate::token::{Kw, Tok, Token, P};

pub type PResult<T> = Result<T, ()>;

/// 一个文件最多报告这么多条语法诊断，避免连锁错误刷屏。
const MAX_DIAGS: usize = 50;

/// 表达式、语句块、类型、模式最多套这么多层。后面的检查、降级、排版都是递归的，不设上限会栈溢出。
const MAX_NEST: usize = 256;

/// `a + b + c`、`x.f().g()`、`else if` 这样连着写，最多这么长：语法树的高度随它增加。
const MAX_CHAIN: usize = 10_000;

pub struct Parser {
    pub(crate) toks: Vec<Token>,
    pub(crate) i: usize,
    pub(crate) diags: Vec<Diag>,
    pub(crate) trial_depth: u32,
    /// 正在分析的是不是测试文件（`_test.x`）。
    pub(crate) test_file: bool,
    /// 在几层 `test` 块里（`expect` 只能写在里面）。
    pub(crate) test_depth: u32,
    /// 在几层语句块里（`together` 只能写在里面）。
    pub(crate) block_depth: u32,
    /// 见过 `reweave { replace ... }`。
    pub(crate) reweaves: bool,
    /// 现在套了几层（[`MAX_NEST`]）。
    pub(crate) nest: usize,
    /// 正在分析的语句或表达式，到现在为止语法树最多有多高（[`MAX_CHAIN`]）。
    pub(crate) tall: usize,
    /// 嵌套太深或者太长，已经放弃分析：不再报别的错误。
    pub(crate) gave_up: bool,
}

/// `test_file`：是不是测试文件（文件名以 `_test.x` 结尾），只有测试文件能写 `test` 块。
pub fn parse(tokens: Vec<Token>, test_file: bool) -> (File, Vec<Diag>) {
    let mut p = Parser::new(tokens);
    p.test_file = test_file;
    let file = p.file();
    (file, p.diags)
}

/// 分析不下去的那种错误。其余的（名字的写法、漏写 `set` 等）不影响语法树。
fn hard(d: &Diag) -> bool {
    d.code < "X0100"
}

/// `UpperCamel`：大写字母开头，只含字母和数字。
pub fn is_upper_camel(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// `snake_case`：小写字母开头，只含小写字母、数字和下划线。
pub fn is_snake(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// 改成 snake_case。开头的 `_` 去掉：`_i` 也不合规定，提示不能还是 `_i`。
fn to_snake(s: &str) -> String {
    let mut out = String::new();
    for (k, c) in s.trim_start_matches('_').chars().enumerate() {
        if c.is_ascii_uppercase() {
            if k > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn to_camel(s: &str) -> String {
    s.split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect()
}

/// 诊断里用的类型名：取第一项路径的最后一段，例如 `Stack[T]` → `Stack`。
fn type_label(ty: &Type) -> String {
    ty.terms.first().and_then(|t| t.path.last()).map(|i| i.name.clone()).unwrap_or_default()
}

/// 能放在 `set` / `<~` 左边的表达式：变量、字段、下标。
pub fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Name(_) | ExprKind::SelfRef => true,
        ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => is_place(base),
        _ => false,
    }
}

impl Parser {
    pub(crate) fn new(toks: Vec<Token>) -> Self {
        Parser { toks, i: 0, diags: Vec::new(), trial_depth: 0, test_file: false, test_depth: 0, block_depth: 0, reweaves: false, nest: 0, tall: 0, gave_up: false }
    }

    // ---------- 基础操作 ----------

    pub(crate) fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    pub(crate) fn peek_n(&self, n: usize) -> &Tok {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].tok
    }

    pub(crate) fn cur(&self) -> &Token {
        &self.toks[self.i]
    }

    /// 往后第 `n` 个词法单元。
    pub(crate) fn peek_at(&self, n: usize) -> &Token {
        &self.toks[(self.i + n).min(self.toks.len() - 1)]
    }

    pub(crate) fn pos(&self) -> Pos {
        let t = self.cur();
        Pos { line: t.line, col: t.col }
    }

    pub(crate) fn bump(&mut self) -> Token {
        let t = self.toks[self.i].clone();
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
        t
    }

    pub(crate) fn at_kw(&self, k: Kw) -> bool {
        *self.peek() == Tok::Kw(k)
    }

    pub(crate) fn at_p(&self, p: P) -> bool {
        *self.peek() == Tok::P(p)
    }

    pub(crate) fn at_ident(&self, s: &str) -> bool {
        matches!(self.peek(), Tok::Ident(x) if x == s)
    }

    pub(crate) fn eat_kw(&mut self, k: Kw) -> bool {
        if self.at_kw(k) {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(crate) fn eat_p(&mut self, p: P) -> bool {
        if self.at_p(p) {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(crate) fn error(&mut self, d: Diag) {
        if self.gave_up {
            return;
        }
        if self.diags.len() < MAX_DIAGS {
            self.diags.push(d);
        } else if hard(&d) && !self.diags.iter().any(hard) {
            // 已经报满了，都是名字的写法之类：至少留一条真正的语法错误。
            self.diags[MAX_DIAGS - 1] = d;
        }
    }

    /// 报告 `d`，这个文件剩下的部分不再分析。
    fn give_up<T>(&mut self, d: Diag) -> PResult<T> {
        self.error(d);
        self.stop();
        Err(())
    }

    pub(crate) fn stop(&mut self) {
        self.gave_up = true;
        self.i = self.toks.len() - 1;
    }

    /// 分析里面的一层：套得太深时放弃。
    pub(crate) fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        if self.nest >= MAX_NEST {
            let pos = self.pos();
            return self.give_up(
                Diag::new("X0034", pos.line, pos.col, format!("nested too deeply, more than {MAX_NEST} levels"))
                    .hint("move the inner part into a const or a function of its own"),
            );
        }
        self.nest += 1;
        let outer = std::mem::take(&mut self.tall);
        let r = f(self);
        self.nest -= 1;
        self.tall = outer.max(self.tall + 1);
        r
    }

    /// 一串里又多了一项：太长时放弃。
    pub(crate) fn longer(&mut self) -> PResult<()> {
        self.tall += 1;
        if self.tall > MAX_CHAIN {
            let pos = self.pos();
            return self.give_up(
                Diag::new("X0034", pos.line, pos.col, format!("the chain is too long, more than {MAX_CHAIN} items"))
                    .hint("split it, and keep the intermediate results in consts"),
            );
        }
        Ok(())
    }

    /// 报"期望……，遇到……"。
    pub(crate) fn fail<T>(&mut self, want: &str) -> PResult<T> {
        let t = self.cur().clone();
        let mut d = Diag::new("X0020", t.line, t.col, format!("expected {want}, found {}", t.tok.describe()));
        if t.tok == Tok::NL {
            d = d.hint("this line ends before the statement is complete; only lines inside ( ) or [ ] can be broken");
        }
        self.error(self.habit(d, want));
        Err(())
    }

    /// 这里像是别的语言的写法时，换上说得出 X 写法的提示。
    fn habit(&self, d: Diag, want: &str) -> Diag {
        match crate::habits::at(&self.toks, self.i, want) {
            Some(h) => Diag { hint: Some(h.hint), fix: h.fix, ..d },
            None => d,
        }
    }

    pub(crate) fn expect_p(&mut self, p: P, want: &str) -> PResult<()> {
        if self.eat_p(p) {
            Ok(())
        } else {
            self.fail(want)
        }
    }

    pub(crate) fn expect_kw(&mut self, k: Kw) -> PResult<()> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            self.fail(&format!("`{}`", k.as_str()))
        }
    }

    pub(crate) fn expect_word(&mut self, w: &str) -> PResult<()> {
        if self.at_ident(w) {
            self.bump();
            Ok(())
        } else {
            self.fail(&format!("`{w}`"))
        }
    }

    pub(crate) fn ident(&mut self, want: &str) -> PResult<Ident> {
        match self.peek().clone() {
            Tok::Ident(name) if name != "_" => {
                let pos = self.pos();
                self.bump();
                Ok(Ident { name, pos })
            }
            _ => self.fail(want),
        }
    }

    /// 值类名字：必须是 snake_case。
    pub(crate) fn value_name(&mut self, what: &str) -> PResult<Ident> {
        let id = self.ident(&format!("the {what} name"))?;
        if !is_snake(&id.name) {
            let d = Diag::new("X0103", id.pos.line, id.pos.col, format!("{what} name `{}` must be snake_case", id.name));
            let good = to_snake(&id.name);
            // `circle(F64)`：只写了类型，没有写名字。
            if what == "parameter" && !self.at_p(P::Colon) && is_upper_camel(&id.name) {
                self.error(d.hint(format!("every item needs a name before its type: `name: {}`", id.name)));
                return Ok(id);
            }
            // 改完还不能用的（`_1`、改成关键字的）不给，免得照着改又报一次。
            self.error(if is_snake(&good) && Kw::from_str(&good).is_none() {
                d.hint(format!("write `{good}`"))
                    .fix(Fix { line: id.pos.line, col: id.pos.col, len: id.name.chars().count() as u32, replace: good })
            } else {
                d.hint("start with a lowercase letter, then use lowercase letters, digits and underscores; it cannot be a keyword".to_string())
            });
        }
        Ok(id)
    }

    /// 类型类名字：必须是 UpperCamel。
    pub(crate) fn type_name(&mut self, what: &str) -> PResult<Ident> {
        let id = self.ident(&format!("the {what} name"))?;
        if !is_upper_camel(&id.name) {
            self.error(
                Diag::new("X0101", id.pos.line, id.pos.col, format!("{what} name `{}` must be UpperCamel", id.name))
                    .hint(format!("write `{}`", to_camel(&id.name)))
                    .fix(Fix { line: id.pos.line, col: id.pos.col, len: id.name.chars().count() as u32, replace: to_camel(&id.name) }),
            );
        }
        Ok(id)
    }

    pub(crate) fn expect_nl(&mut self) -> PResult<()> {
        match self.peek() {
            Tok::NL => {
                self.bump();
                Ok(())
            }
            Tok::Eof => Ok(()),
            _ => {
                let t = self.cur().clone();
                let d = Diag::new("X0020", t.line, t.col, format!("expected the end of the line, found {}", t.tok.describe()))
                    .hint("write one thing per line; the statement should have ended here");
                self.error(self.habit(d, "the end of the line"));
                Err(())
            }
        }
    }

    pub(crate) fn skip_nl(&mut self) {
        while *self.peek() == Tok::NL {
            self.bump();
        }
    }

    /// 出错后恢复：从 `start`（出错的声明或语句的开头）起，跳过已打开的大括号块，
    /// 停在同一层的下一行开头。遇到属于外层的 `}` 就停下，不读掉它。
    pub(crate) fn recover_to(&mut self, start: usize) {
        let mut depth: i32 = self.toks[start..self.i]
            .iter()
            .map(|t| match t.tok {
                Tok::P(P::LBrace) => 1,
                Tok::P(P::RBrace) => -1,
                _ => 0,
            })
            .sum();
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::NL if depth <= 0 => {
                    self.bump();
                    return;
                }
                Tok::P(P::RBrace) if depth <= 0 => return,
                Tok::P(P::LBrace) => depth += 1,
                Tok::P(P::RBrace) => depth -= 1,
                _ => {}
            }
            self.bump();
        }
    }

    fn int_value(&mut self, want: &str) -> PResult<u64> {
        if let Tok::Int(s) = self.peek().clone() {
            if let Ok(v) = s.parse::<u64>() {
                self.bump();
                return Ok(v);
            }
        }
        self.fail(want)
    }

    fn version(&mut self) -> PResult<u64> {
        self.expect_p(P::At, "a version `@N`")?;
        self.int_value("a version (a whole number)")
    }

    // ---------- 文档注释 ----------

    pub(crate) fn docs(&mut self) -> Option<Doc> {
        let mut lines = Vec::new();
        let mut pos = None;
        while let Tok::Doc(text) = self.peek().clone() {
            if pos.is_none() {
                pos = Some(self.pos());
            }
            lines.push(text);
            self.bump();
            self.skip_nl();
        }
        pos.map(|pos| Doc { lines, pos })
    }

    pub(crate) fn dangling_doc(&mut self, doc: &Option<Doc>) {
        if let Some(d) = doc {
            self.error(
                Diag::new("X0903", d.pos.line, d.pos.col, "a doc comment must be followed directly by a declaration")
                    .hint("move it to the line above the declaration it describes; for a note to readers only, use `//`"),
            );
        }
    }

    fn require_doc(&mut self, doc: &Option<Doc>, pos: Pos, what: &str) {
        if doc.is_none() {
            self.error(
                Diag::new("X0901", pos.line, pos.col, format!("{what} has no doc comment"))
                    .hint("write `/// description` on the line above it; doc comments become the descriptions that models read"),
            );
        }
    }

    /// 文档里形如 `参数名: 说明` 的行必须对应真实的参数。
    fn check_param_docs(&mut self, doc: &Option<Doc>, params: &[Param]) {
        let Some(d) = doc else { return };
        let mut bad = Vec::new();
        for (k, line) in d.lines.iter().enumerate() {
            if let Some((name, rest)) = line.split_once(':') {
                if is_snake(name) && !rest.starts_with("//") && !params.iter().any(|p| p.name.name == name) {
                    bad.push((d.pos.line + k as u32, name.to_string()));
                }
            }
        }
        for (line, name) in bad {
            let names: Vec<&str> = params.iter().map(|p| p.name.name.as_str()).collect();
            self.error(
                Diag::new("X0902", line, d.pos.col, format!("the doc comment describes a parameter `{name}`, but there is no such parameter"))
                    .hint(if names.is_empty() { "this declaration has no parameters".to_string() } else { format!("the parameters are {}", names.join(", ")) }),
            );
        }
    }

    // ---------- 文件与声明 ----------

    fn file(&mut self) -> File {
        let mut uses = Vec::new();
        let mut items = Vec::new();
        loop {
            self.skip_nl();
            if *self.peek() == Tok::Eof {
                break;
            }
            let doc = self.docs();
            if *self.peek() == Tok::Eof {
                self.dangling_doc(&doc);
                break;
            }
            if self.at_kw(Kw::Use) {
                if !items.is_empty() {
                    let pos = self.pos();
                    self.error(Diag::new("X0022", pos.line, pos.col, "`use` must come first in the file, before every declaration"));
                }
                self.dangling_doc(&doc);
                let start = self.i;
                match self.use_decl() {
                    Ok(u) => uses.push(u),
                    Err(()) => self.recover_top(start),
                }
                continue;
            }
            let start = self.i;
            match self.item(doc) {
                Ok(it) => items.push(it),
                Err(()) => self.recover_top(start),
            }
        }
        File { uses, items, reweaves: self.reweaves }
    }

    /// 顶层的恢复：保证至少前进一个词法单元（例如多出来的 `}`）。
    fn recover_top(&mut self, start: usize) {
        self.recover_to(start);
        if self.i == start {
            self.bump();
        }
    }

    fn use_decl(&mut self) -> PResult<Use> {
        let pos = self.pos();
        self.bump();
        let mut path = vec![self.value_name("module")?];
        while self.eat_p(P::Dot) {
            path.push(self.value_name("module")?);
        }
        let alias = if self.eat_kw(Kw::As) { Some(self.value_name("module alias")?) } else { None };
        self.expect_nl()?;
        Ok(Use { path, alias, pos })
    }

    fn item(&mut self, doc: Option<Doc>) -> PResult<Item> {
        let pos = self.pos();
        let public = self.eat_kw(Kw::Pub);
        let kind = match self.peek() {
            Tok::Kw(Kw::Strand) => {
                if public {
                    self.error(Diag::new("X0023", pos.line, pos.col, "a strand cannot be `pub`").hint("strands are used through need and give, not through use"));
                }
                ItemKind::Strand(self.strand()?)
            }
            Tok::Kw(Kw::Interface) => ItemKind::Interface(self.interface()?),
            Tok::Kw(Kw::Record) => ItemKind::Record(self.record()?),
            Tok::Kw(Kw::Choice) => ItemKind::Choice(self.choice()?),
            Tok::Kw(Kw::Distinct) => ItemKind::Distinct(self.distinct()?),
            Tok::Kw(Kw::Membrane) => ItemKind::Membrane(self.membrane()?),
            Tok::Kw(Kw::Fn) => ItemKind::Fn(self.fn_decl()?),
            // `native fn`：上下文词 native，后面紧跟 fn（std.md 第 1 节）。
            Tok::Ident(w) if w == "native" && *self.peek_n(1) == Tok::Kw(Kw::Fn) => {
                self.bump();
                ItemKind::Fn(self.native_fn()?)
            }
            Tok::Kw(Kw::Act) => ItemKind::Act(self.act_decl()?),
            Tok::Kw(Kw::Const) => ItemKind::Const(self.const_decl(false)?),
            Tok::Kw(Kw::Test) => {
                if public {
                    self.error(Diag::new("X0020", pos.line, pos.col, "`test` cannot be `pub`").hint("tests are never public; remove pub"));
                }
                if !self.test_file {
                    let t = self.pos();
                    self.error(
                        Diag::new("X0026", t.line, t.col, "`test` can only be written in a test file")
                            .hint("the name of a test file ends in _test.x, such as shapes_test.x"),
                    );
                }
                ItemKind::Test(self.test_decl()?)
            }
            _ => return self.fail("a declaration (strand, interface, record, choice, distinct, membrane, fn, act, const or test)"),
        };
        self.expect_nl()?;
        let (label, must) = match &kind {
            ItemKind::Strand(s) => (format!("strand `{}`", s.name.name), true),
            ItemKind::Interface(x) => (format!("interface `{}`", x.name.name), true),
            ItemKind::Membrane(x) => (format!("membrane `{}`", x.name.name), true),
            ItemKind::Record(x) => (format!("public record `{}`", x.name.name), public),
            ItemKind::Choice(x) => (format!("public choice `{}`", x.name.name), public),
            ItemKind::Distinct(x) => (format!("public type `{}`", x.name.name), public),
            ItemKind::Fn(x) => match &x.owner {
                Some(FnOwner::Receiver { ty, .. }) => (format!("public method `{}.{}`", type_label(ty), x.sig.name.name), public),
                Some(FnOwner::Type(t)) => (format!("public function `{}.{}`", t.name, x.sig.name.name), public),
                None => (format!("public function `{}`", x.sig.name.name), public),
            },
            ItemKind::Act(x) => (format!("public act `{}`", x.sig.name.name), public),
            ItemKind::Const(x) => (format!("public constant `{}`", x.name.name), public),
            ItemKind::Test(_) => (String::new(), false),
        };
        if must {
            self.require_doc(&doc, pos, &label);
        }
        match &kind {
            ItemKind::Fn(f) => {
                let mut params = f.sig.params.clone();
                if let Some(FnOwner::Receiver { name, ty, .. }) = &f.owner {
                    params.push(Param { name: name.clone(), ty: ty.clone() });
                }
                self.check_param_docs(&doc, &params)
            }
            ItemKind::Act(a) => self.check_param_docs(&doc, &a.sig.params),
            _ => {}
        }
        Ok(Item { doc, public, kind, pos })
    }

    /// 读 `{` 和其后的换行。返回 false 表示是空块 `{}`，已经读完。
    fn body_open(&mut self) -> PResult<bool> {
        self.expect_p(P::LBrace, "`{`")?;
        if self.eat_p(P::RBrace) {
            return Ok(false);
        }
        self.expect_nl()?;
        Ok(true)
    }

    /// 在块体里读下一个成员之前调用：跳过空行；遇到 `}` 就读掉并返回 true。
    fn body_end(&mut self) -> PResult<bool> {
        self.skip_nl();
        if self.eat_p(P::RBrace) {
            return Ok(true);
        }
        if *self.peek() == Tok::Eof {
            return self.fail("`}`");
        }
        Ok(false)
    }

    fn strand(&mut self) -> PResult<Strand> {
        self.bump();
        let name = self.type_name("strand")?;
        let version = self.version()?;
        let mut members = Vec::new();
        let mut weaves = 0;
        if self.body_open()? {
            while !self.body_end()? {
                let doc = self.docs();
                if self.at_p(P::RBrace) {
                    self.dangling_doc(&doc);
                    continue;
                }
                let start = self.i;
                match self.member(doc, &mut weaves) {
                    Ok(m) => members.push(m),
                    Err(()) => self.recover_to(start),
                }
            }
        }
        Ok(Strand { name, version, members })
    }

    /// 上下文词 `many`，写在 `need`、`give` 的接口后面。
    fn eat_many(&mut self) -> bool {
        let many = self.at_ident("many");
        if many {
            self.bump();
        }
        many
    }

    fn iface_ref(&mut self) -> PResult<IfaceRef> {
        let mut path = vec![self.ident("an interface name")?];
        while self.eat_p(P::Dot) {
            path.push(self.ident("an interface name")?);
        }
        self.expect_p(P::At, "the major version of the interface `@N`")?;
        let major = self.int_value("a major version (a whole number)")?;
        Ok(IfaceRef { path, major })
    }

    fn member(&mut self, doc: Option<Doc>, weaves: &mut u32) -> PResult<Member> {
        let pos = self.pos();
        let kind = match self.peek().clone() {
            Tok::Kw(Kw::Need) => {
                self.bump();
                let key = self.value_name("dependency key")?;
                self.expect_p(P::Colon, "`:`")?;
                let iface = self.iface_ref()?;
                // 两个都写的由类型检查报（X0455）。
                let mut optional = self.eat_kw(Kw::Optional);
                let many = self.eat_many();
                optional |= self.eat_kw(Kw::Optional);
                MemberKind::Need(Need { key, iface, optional, many })
            }
            Tok::Kw(Kw::Give) => {
                self.bump();
                let key = self.value_name("provided key")?;
                self.expect_p(P::Colon, "`:`")?;
                let iface = self.iface_ref()?;
                self.require_doc(&doc, pos, &format!("provided key `{}`", key.name));
                let many = self.eat_many();
                MemberKind::Give(Give { key, iface, many })
            }
            Tok::Kw(Kw::Keep) => {
                self.bump();
                let name = self.value_name("keep")?;
                self.expect_p(P::Colon, "`:`")?;
                let ty = self.type_()?;
                self.expect_p(P::Eq, "`=`")?;
                let init = self.expr()?;
                MemberKind::Keep(Keep { name, ty, init })
            }
            Tok::Kw(Kw::Var) => {
                self.bump();
                let name = self.value_name("field")?;
                self.expect_p(P::Colon, "`:` (a field of a strand must have a type)")?;
                let ty = self.type_()?;
                self.expect_p(P::Eq, "`=`")?;
                let init = self.expr()?;
                MemberKind::Var(FieldVar { name, ty, init })
            }
            Tok::Kw(Kw::Const) => MemberKind::Const(self.const_decl(false)?),
            Tok::Kw(Kw::Weave) => {
                self.bump();
                *weaves += 1;
                if *weaves > 1 {
                    self.error(Diag::new("X0408", pos.line, pos.col, "a strand can only have one `weave` block").hint("merge the two blocks into one"));
                }
                MemberKind::Weave(self.block()?)
            }
            Tok::Kw(Kw::During) => MemberKind::During(self.during()?),
            Tok::Kw(Kw::Fn) => {
                let f = self.fn_decl()?;
                if f.owner.is_some() {
                    self.error(
                        Diag::new("X0025", pos.line, pos.col, "methods and functions on a type belong at the top level of the file, not in a strand")
                            .hint("a fn in a strand already belongs to it, so remove the receiver; to add a method to a type, move it to the top level"),
                    );
                }
                self.check_param_docs(&doc, &f.sig.params);
                MemberKind::Fn(f)
            }
            Tok::Kw(Kw::Act) => {
                let a = self.act_decl()?;
                self.check_param_docs(&doc, &a.sig.params);
                MemberKind::Act(a)
            }
            Tok::Kw(Kw::Tool) => {
                let t = self.tool()?;
                self.require_doc(&doc, pos, &format!("tool `{}`", t.name.name));
                self.check_param_docs(&doc, &t.params);
                MemberKind::Tool(t)
            }
            Tok::Kw(Kw::Migrate) => {
                self.bump();
                if *self.peek() == Tok::Kw(Kw::From) {
                    let p = self.pos();
                    self.error(
                        Diag::new("X0020", p.line, p.col, "`migrate` must be followed by the keep to migrate")
                            .hint("write `migrate name from OldType as old { ... }` (types.md 9.5)"),
                    );
                    return Err(());
                }
                let keep = self.value_name("migrated keep")?;
                self.expect_kw(Kw::From)?;
                let from = self.type_()?;
                self.expect_kw(Kw::As)?;
                let binding = self.value_name("old state")?;
                let body = self.block()?;
                MemberKind::Migrate(Migrate { keep, from, binding, body })
            }
            Tok::Kw(Kw::Test) => {
                self.error(
                    Diag::new("X0026", pos.line, pos.col, "`test` belongs at the top level of a test file, not in a strand")
                        .hint("move it to the top level of a file whose name ends in _test.x"),
                );
                return Err(());
            }
            Tok::Kw(Kw::Pub) => {
                self.error(
                    Diag::new("X0020", pos.line, pos.col, "members of a strand are not marked `pub`")
                        .hint("remove `pub`: tools are already public; to let other strands call a function, declare it in an interface and provide it with `give`"),
                );
                return Err(());
            }
            _ => return self.fail("a member of a strand (need, give, keep, var, const, weave, during, fn, act, tool or migrate)"),
        };
        self.expect_nl()?;
        Ok(Member { doc, kind, pos })
    }

    fn interface(&mut self) -> PResult<Interface> {
        self.bump();
        let name = self.type_name("interface")?;
        let version = self.version()?;
        let remote = self.at_ident("remote");
        if remote {
            self.bump();
        }
        let resource = !remote && self.at_ident("resource");
        if resource {
            self.bump();
        }
        let mut members = Vec::new();
        if self.body_open()? {
            while !self.body_end()? {
                let doc = self.docs();
                if self.at_p(P::RBrace) {
                    self.dangling_doc(&doc);
                    continue;
                }
                let pos = self.pos();
                let start = self.i;
                let sig = match self.peek() {
                    Tok::Kw(Kw::Fn) => {
                        self.bump();
                        match self.fn_owner() {
                            Ok(Some(_)) => {
                                self.error(
                                    Diag::new("X0025", pos.line, pos.col, "an interface can only contain function signatures, not methods or functions on a type")
                                        .hint("remove the receiver or type name after fn"),
                                );
                                self.fn_sig_rest().map(Sig::Fn)
                            }
                            Ok(None) => self.fn_sig_rest().map(Sig::Fn),
                            Err(()) => Err(()),
                        }
                    }
                    Tok::Kw(Kw::Act) => self.act_sig().map(Sig::Act),
                    _ => self.fail("a member of an interface (the signature of a fn or act)"),
                };
                let sig = match sig.and_then(|s| self.expect_nl().map(|_| s)) {
                    Ok(s) => s,
                    Err(()) => {
                        self.recover_to(start);
                        continue;
                    }
                };
                let params = match &sig {
                    Sig::Fn(f) => f.params.clone(),
                    Sig::Act(a) => a.params.clone(),
                };
                self.check_param_docs(&doc, &params);
                members.push(IfaceMember { doc, sig, pos });
            }
        }
        Ok(Interface { name, version, remote, resource, members })
    }

    fn record(&mut self) -> PResult<Record> {
        self.bump();
        let name = self.type_name("record")?;
        let generics = self.generics()?;
        let version = if self.at_p(P::At) { Some(self.version()?) } else { None };
        let mut fields = Vec::new();
        if self.body_open()? {
            while !self.body_end()? {
                let doc = self.docs();
                if self.at_p(P::RBrace) {
                    self.dangling_doc(&doc);
                    continue;
                }
                let start = self.i;
                let f = (|| -> PResult<RecField> {
                    let private = if self.at_ident("private") && matches!(self.peek_n(1), Tok::Ident(_)) {
                        let pos = self.pos();
                        self.bump();
                        Some(pos)
                    } else {
                        if crate::habits::field_modifier(self.peek(), self.peek_n(1)) {
                            let p = self.pos();
                            self.error(Diag::new("X0020", p.line, p.col, "unexpected field modifier")
                                .hint("fields are public by default; to hide a field write `private` before its name"));
                            self.bump();
                        }
                        None
                    };
                    let name = self.value_name("field")?;
                    self.expect_p(P::Colon, "`:`")?;
                    let ty = self.type_()?;
                    let default = if self.eat_p(P::Eq) { Some(self.expr()?) } else { None };
                    self.expect_nl()?;
                    Ok(RecField { doc, private, name, ty, default })
                })();
                match f {
                    Ok(f) => fields.push(f),
                    Err(()) => self.recover_to(start),
                }
            }
        }
        Ok(Record { name, generics, version, fields })
    }

    fn choice(&mut self) -> PResult<Choice> {
        self.bump();
        let name = self.type_name("choice")?;
        let generics = self.generics()?;
        let mut variants = Vec::new();
        if self.body_open()? {
            while !self.body_end()? {
                let doc = self.docs();
                if self.at_p(P::RBrace) {
                    self.dangling_doc(&doc);
                    continue;
                }
                let start = self.i;
                let v = (|| -> PResult<Variant> {
                    let name = self.value_name("case")?;
                    let fields = if self.at_p(P::LParen) { Some(self.params()?) } else { None };
                    self.expect_nl()?;
                    Ok(Variant { doc, name, fields })
                })();
                match v {
                    Ok(v) => variants.push(v),
                    Err(()) => self.recover_to(start),
                }
            }
        }
        Ok(Choice { name, generics, variants })
    }

    fn distinct(&mut self) -> PResult<Distinct> {
        self.bump();
        let name = self.type_name("distinct type")?;
        self.expect_p(P::Eq, "`=`")?;
        let ty = self.type_()?;
        Ok(Distinct { name, ty })
    }

    fn membrane(&mut self) -> PResult<Membrane> {
        self.bump();
        let name = self.type_name("membrane")?;
        let version = self.version()?;
        self.expect_p(P::LBrace, "`{`")?;
        self.expect_nl()?;
        self.skip_nl();
        self.expect_kw(Kw::From)?;
        self.expect_word("shared")?;
        let source = match self.peek().clone() {
            Tok::Str(parts) => match parts.as_slice() {
                [crate::token::StrPart::Lit(s)] if !s.trim().is_empty() => {
                    self.bump();
                    s.clone()
                }
                [] | [crate::token::StrPart::Lit(_)] => {
                    let p = self.pos();
                    self.bump();
                    self.error(Diag::new("X0020", p.line, p.col, "the name of shared memory cannot be empty").hint("write the name under which the other program shares the memory, such as `from shared \"Local\\\\my_game\"`"));
                    String::new()
                }
                _ => return self.fail("a string without interpolation"),
            },
            _ => return self.fail("the name of the shared memory (a string)"),
        };
        self.expect_nl()?;
        let mut fields = Vec::new();
        while !self.body_end()? {
            let doc = self.docs();
            if self.at_p(P::RBrace) {
                self.dangling_doc(&doc);
                continue;
            }
            let start = self.i;
            let f = (|| -> PResult<MemField> {
                self.expect_word("field")?;
                let name = self.value_name("field")?;
                self.expect_p(P::Colon, "`:`")?;
                let ty = self.type_()?;
                self.expect_word("at")?;
                let offset = match self.peek().clone() {
                    Tok::Int(s) => {
                        self.bump();
                        s
                    }
                    _ => return self.fail("the offset of the field (a whole number)"),
                };
                let access = if self.at_ident("read") {
                    self.bump();
                    Access::Read
                } else if self.at_ident("write") {
                    self.bump();
                    if self.at_ident("layered") {
                        self.bump();
                        Access::WriteLayered
                    } else {
                        Access::Write
                    }
                } else {
                    return self.fail("`read`, `write` or `write layered`");
                };
                self.expect_nl()?;
                Ok(MemField { doc, name, ty, offset, access })
            })();
            match f {
                Ok(f) => fields.push(f),
                Err(()) => self.recover_to(start),
            }
        }
        Ok(Membrane { name, version, source, fields })
    }

    // ---------- 签名 ----------

    fn generics(&mut self) -> PResult<Vec<GenParam>> {
        let mut out = Vec::new();
        if !self.eat_p(P::LBracket) {
            return Ok(out);
        }
        loop {
            let name = self.type_name("type parameter")?;
            let mut bounds = Vec::new();
            if self.eat_p(P::Colon) {
                loop {
                    let b = self.ident("constraint")?;
                    if !matches!(b.name.as_str(), "Eq" | "Order" | "Hash" | "Json") {
                        self.error(
                            Diag::new("X0120", b.pos.line, b.pos.col, format!("there is no constraint `{}`", b.name))
                                .hint("the constraints are Eq, Order, Hash and Json"),
                        );
                    }
                    bounds.push(b);
                    if !self.eat_p(P::Plus) {
                        break;
                    }
                }
            }
            out.push(GenParam { name, bounds });
            if !self.eat_p(P::Comma) {
                break;
            }
        }
        self.expect_p(P::RBracket, "`]`")?;
        Ok(out)
    }

    pub(crate) fn params(&mut self) -> PResult<Vec<Param>> {
        self.expect_p(P::LParen, "`(`")?;
        let mut out = Vec::new();
        if self.eat_p(P::RParen) {
            return Ok(out);
        }
        loop {
            let name = self.value_name("parameter")?;
            self.expect_p(P::Colon, "`:` (a parameter must have a type)")?;
            let ty = self.type_()?;
            out.push(Param { name, ty });
            if self.eat_p(P::Comma) {
                if self.at_p(P::RParen) {
                    break;
                }
                continue;
            }
            break;
        }
        self.expect_p(P::RParen, "`)` or `,`")?;
        Ok(out)
    }

    fn uses(&mut self) -> PResult<Vec<Effect>> {
        let mut out = Vec::new();
        if !self.eat_kw(Kw::Uses) {
            return Ok(out);
        }
        loop {
            if self.eat_kw(Kw::Pay) {
                out.push(Effect::Pay);
            } else if self.eat_kw(Kw::Fire) {
                out.push(Effect::Fire);
            } else if self.eat_kw(Kw::Reweave) {
                out.push(Effect::Reweave);
            } else {
                return self.fail("an effect: `pay`, `fire` or `reweave`");
            }
            if !self.eat_p(P::Comma) {
                break;
            }
        }
        Ok(out)
    }

    fn ret(&mut self) -> PResult<Option<Type>> {
        if self.eat_p(P::Arrow) {
            Ok(Some(self.type_()?))
        } else {
            Ok(None)
        }
    }

    /// `fn` 之后、函数名之前：`(接收者: 类型)` 或 `类型名.`。
    fn fn_owner(&mut self) -> PResult<Option<FnOwner>> {
        if self.eat_p(P::LParen) {
            let mutable = self.eat_kw(Kw::Var);
            let name = self.value_name("receiver")?;
            self.expect_p(P::Colon, "`:` (a receiver must have a type)")?;
            let ty = self.type_()?;
            self.expect_p(P::RParen, "`)`")?;
            return Ok(Some(FnOwner::Receiver { name, ty, mutable }));
        }
        if matches!(self.peek(), Tok::Ident(_)) && *self.peek_n(1) == Tok::P(P::Dot) {
            let ty = self.type_name("type")?;
            self.bump();
            return Ok(Some(FnOwner::Type(ty)));
        }
        Ok(None)
    }

    /// 函数签名中函数名及其后的部分（`fn` 和所属类型已经读过）。
    fn fn_sig_rest(&mut self) -> PResult<FnSig> {
        let name = self.value_name("function")?;
        let generics = self.generics()?;
        let params = self.params()?;
        let ret = self.ret()?;
        let uses = self.uses()?;
        Ok(FnSig { name, generics, params, ret, uses })
    }

    fn fn_decl(&mut self) -> PResult<FnDecl> {
        self.bump();
        let owner = self.fn_owner()?;
        let sig = self.fn_sig_rest()?;
        let body = self.block()?;
        Ok(FnDecl { owner, sig, native: false, body })
    }

    /// `native fn 名字(参数) -> 类型`：只有签名，没有函数体。
    fn native_fn(&mut self) -> PResult<FnDecl> {
        let pos = self.pos();
        self.bump();
        let owner = self.fn_owner()?;
        if owner.is_some() {
            self.error(Diag::new("X0020", pos.line, pos.col, "`native fn` cannot be a method or a function on a type").hint("write an ordinary function: native fn name(parameters) -> Type"));
        }
        let sig = self.fn_sig_rest()?;
        if *self.peek() == Tok::P(P::LBrace) {
            let b = self.pos();
            self.error(Diag::new("X0020", b.line, b.col, "`native fn` has no body").hint("the native part of the standard library provides the body; to write it in X, remove native"));
            self.block()?;
        }
        Ok(FnDecl { owner, sig, native: true, body: Block { stmts: Vec::new(), pos } })
    }

    fn test_decl(&mut self) -> PResult<TestDecl> {
        self.bump();
        let t = self.cur().clone();
        let desc = match &t.tok {
            Tok::Str(parts) => {
                let mut s = String::new();
                for part in parts {
                    match part {
                        crate::token::StrPart::Lit(x) => s.push_str(x),
                        crate::token::StrPart::Interp { .. } => {
                            self.error(Diag::new("X0020", t.line, t.col, "the description of a test cannot contain an interpolation").hint("write an ordinary string"));
                            return Err(());
                        }
                    }
                }
                if s.is_empty() {
                    self.error(Diag::new("X0020", t.line, t.col, "the description of a test cannot be empty").hint("say in one sentence what the test checks"));
                    return Err(());
                }
                self.bump();
                s
            }
            _ => return self.fail("the description of the test (a string)"),
        };
        self.test_depth += 1;
        let body = self.block();
        self.test_depth -= 1;
        Ok(TestDecl { desc, body: body? })
    }

    fn act_sig(&mut self) -> PResult<ActSig> {
        self.bump();
        let name = self.value_name("act")?;
        let generics = self.generics()?;
        let params = self.params()?;
        let ret = self.ret()?;
        let commutes = self.eat_kw(Kw::Commutes);
        Ok(ActSig { name, generics, params, ret, commutes })
    }

    fn act_decl(&mut self) -> PResult<ActDecl> {
        let sig = self.act_sig()?;
        self.expect_p(P::LBrace, "`{`")?;
        self.expect_nl()?;
        self.skip_nl();
        self.expect_kw(Kw::Forward)?;
        let forward = self.block()?;
        self.expect_nl()?;
        self.skip_nl();
        self.expect_kw(Kw::Backward)?;
        let backward_arg = if self.eat_p(P::LParen) {
            let a = self.value_name("backward parameter")?;
            self.expect_p(P::RParen, "`)`")?;
            Some(a)
        } else {
            None
        };
        let backward = self.block()?;
        self.expect_nl()?;
        self.skip_nl();
        self.expect_p(P::RBrace, "`}` (an act only contains forward and backward)")?;
        Ok(ActDecl { sig, forward, backward_arg, backward })
    }

    fn tool(&mut self) -> PResult<Tool> {
        let pos = self.pos();
        self.bump();
        let name = self.value_name("tool")?;
        let params = self.params()?;
        let ret = self.ret()?;
        let uses = self.uses()?;
        let body = self.block_with(true)?;
        let drafts = body.stmts.iter().filter(|s| matches!(s.kind, StmtKind::Draft(_))).count();
        let applies = body.stmts.iter().filter(|s| matches!(s.kind, StmtKind::Apply { .. })).count();
        if drafts > 1 || applies > 1 || (applies == 1 && drafts == 0) {
            self.error(
                Diag::new("X0406", pos.line, pos.col, format!("tool `{}` has a wrong number of draft or apply blocks: {} draft, {} apply", name.name, drafts, applies))
                    .hint("a tool has at most one draft and one apply, and apply needs a draft"),
            );
        }
        Ok(Tool { name, params, ret, uses, body })
    }

    fn const_decl(&mut self, allow_else: bool) -> PResult<ConstDecl> {
        self.bump();
        if !allow_else && self.at_record_lit(0) {
            return self.fail("a constant name (only a local `const` can take a record apart)");
        }
        let name = self.value_name("constant")?;
        let ty = if self.eat_p(P::Colon) { Some(self.type_()?) } else { None };
        self.expect_p(P::Eq, "`=`")?;
        let value = self.expr()?;
        let else_ = if self.at_kw(Kw::Else) {
            let pos = self.pos();
            if !allow_else {
                self.error(Diag::new("X0020", pos.line, pos.col, "only a const inside a function can have else"));
            }
            self.bump();
            let binding = if self.eat_p(P::Pipe) {
                let b = self.value_name("error")?;
                self.expect_p(P::Pipe, "`|`")?;
                Some(b)
            } else {
                None
            };
            Some(ElseClause { binding, body: self.block()? })
        } else {
            None
        };
        Ok(ConstDecl { name, ty, value, else_ })
    }

    // ---------- 类型 ----------

    pub(crate) fn type_(&mut self) -> PResult<Type> {
        self.nested(Self::type_inner)
    }

    fn type_inner(&mut self) -> PResult<Type> {
        let pos = self.pos();
        let mut terms = vec![self.type_term()?];
        while self.eat_p(P::Pipe) {
            terms.push(self.type_term()?);
        }
        Ok(Type { terms, pos })
    }

    fn type_term(&mut self) -> PResult<TypeTerm> {
        let view = self.eat_kw(Kw::View);
        let mut path = vec![self.ident("a type")?];
        while self.eat_p(P::Dot) {
            path.push(self.ident("a type")?);
        }
        // 类型路径的最后一段是类型名，必须是 UpperCamel（5.10）；前面几段是模块名。
        let last = path.last().expect("a path has at least one part");
        if !is_upper_camel(&last.name) {
            let (name, pos) = (last.name.clone(), last.pos);
            let (hint, to) = match crate::habits::type_name(&name).filter(|_| path.len() == 1) {
                Some((h, to)) => (h, to.map(str::to_string)),
                None => (format!("write `{}`; the last part of a type path is the type name, the parts before it are the module", to_camel(&name)), Some(to_camel(&name))),
            };
            let d = Diag::new("X0101", pos.line, pos.col, format!("type name `{name}` must be UpperCamel")).hint(hint);
            let len = name.chars().count() as u32;
            self.error(Diag { fix: to.map(|replace| Fix { line: pos.line, col: pos.col, len, replace }), ..d });
        }
        let mut args = Vec::new();
        if self.eat_p(P::LBracket) {
            loop {
                args.push(self.type_()?);
                if self.eat_p(P::Comma) {
                    if self.at_p(P::RBracket) {
                        break;
                    }
                    continue;
                }
                break;
            }
            self.expect_p(P::RBracket, "`]`")?;
        }
        let version = if self.at_p(P::At) { Some(self.version()?) } else { None };
        let refine = if self.eat_kw(Kw::In) {
            Some(self.refine(RefineKind::In)?)
        } else if self.at_ident("len") && matches!(self.peek_n(1), Tok::Int(_) | Tok::P(P::Minus)) {
            self.bump();
            Some(self.refine(RefineKind::Len)?)
        } else {
            None
        };
        Ok(TypeTerm { view, path, args, version, refine })
    }

    fn signed_lit(&mut self) -> PResult<String> {
        let neg = self.eat_p(P::Minus);
        let s = match self.peek().clone() {
            Tok::Int(s) | Tok::Float(s) => {
                self.bump();
                s
            }
            _ => return self.fail("the bound of a range (a number)"),
        };
        Ok(if neg { format!("-{s}") } else { s })
    }

    fn refine(&mut self, kind: RefineKind) -> PResult<Refine> {
        let lo = self.signed_lit()?;
        let inclusive = if self.eat_p(P::DotDotEq) {
            true
        } else if self.eat_p(P::DotDot) {
            false
        } else {
            return self.fail("`..` or `..=`");
        };
        let hi = self.signed_lit()?;
        Ok(Refine { kind, lo, hi, inclusive })
    }

    // ---------- 语句 ----------

    pub(crate) fn block(&mut self) -> PResult<Block> {
        self.block_with(false)
    }

    /// `tool_top`：这是工具体的顶层，允许 `draft` / `apply`。
    fn block_with(&mut self, tool_top: bool) -> PResult<Block> {
        self.block_depth += 1;
        let r = self.nested(|p| p.block_inner(tool_top));
        self.block_depth -= 1;
        r
    }

    fn block_inner(&mut self, tool_top: bool) -> PResult<Block> {
        let pos = self.pos();
        let mut stmts = Vec::new();
        if self.body_open()? {
            while !self.body_end()? {
                if matches!(self.peek(), Tok::Doc(_)) {
                    let d = self.docs();
                    self.dangling_doc(&d);
                    continue;
                }
                let start = self.i;
                match self.stmt(tool_top) {
                    Ok(s) => stmts.push(s),
                    Err(()) => self.recover_to(start),
                }
            }
        }
        Ok(Block { stmts, pos })
    }

    fn during(&mut self) -> PResult<During> {
        self.bump();
        let dep = self.value_name("dependency key")?;
        let body = self.block()?;
        Ok(During { dep, body })
    }

    fn stmt(&mut self, tool_top: bool) -> PResult<Stmt> {
        let outer = std::mem::take(&mut self.tall);
        let r = self.stmt_inner(tool_top);
        self.tall = outer.max(self.tall);
        r
    }

    fn loop_name(&mut self) -> PResult<Option<Ident>> {
        if self.at_ident("_") {
            self.bump();
            Ok(None)
        } else {
            self.value_name("loop variable").map(Some)
        }
    }

    fn stmt_inner(&mut self, tool_top: bool) -> PResult<Stmt> {
        let pos = self.pos();
        let label = if matches!(self.peek(), Tok::Ident(_)) && self.peek_n(1) == &Tok::P(P::Colon)
            && matches!(self.peek_n(2), Tok::Kw(Kw::For | Kw::While)) && self.peek_at(2).line == pos.line
        {
            let name = self.value_name("loop label")?;
            self.bump();
            Some(name)
        } else {
            None
        };
        // resource 是上下文词。复用 const 的解包、fire 和补偿语法，不改变同名变量和函数。
        let resource = self.at_ident("resource") && matches!(self.peek_n(1), Tok::Ident(_)) && matches!(self.peek_n(2), Tok::P(P::Eq));
        let head = if resource { Tok::Kw(Kw::Const) } else { self.peek().clone() };
        let kind = match head {
            // `const 名字 = fire ...`：取 fire 的结果（types.md 8.1）。
            Tok::Kw(Kw::Const)
                if matches!(self.peek_n(1), Tok::Ident(_))
                    && matches!(self.peek_n(2), Tok::P(P::Eq))
                    && matches!(self.peek_n(3), Tok::Kw(Kw::Fire)) =>
            {
                self.bump();
                let name = self.value_name("constant")?;
                self.expect_p(P::Eq, "`=`")?;
                let StmtKind::Fire { action, compensate, after_quiet, .. } = self.fire()? else { unreachable!("fire() only returns Fire") };
                if after_quiet {
                    self.error(
                        Diag::new("X0031", name.pos.line, name.pos.col, "a fire with `after quiet` runs only once the strand is quiet, so its result cannot be used")
                            .hint("remove `const name =`, or remove `after quiet`"),
                    );
                }
                StmtKind::Fire { action, compensate, after_quiet, bind: Some(name) }
            }
            Tok::Kw(Kw::Const | Kw::Var) if self.at_record_lit(1) => {
                if self.at_kw(Kw::Var) {
                    self.error(Diag::new("X0020", pos.line, pos.col, "only `const` can take a record apart")
                        .hint("take the parts with `const`, then copy the one that changes into a `var`"));
                }
                self.bump();
                let pat = self.pattern()?;
                if !matches!(pat, Pattern::Record { .. }) {
                    return self.fail("a record pattern");
                }
                self.expect_p(P::Eq, "`=`")?;
                let value = self.expr()?;
                StmtKind::Unpack { pat, value }
            }
            Tok::Kw(Kw::Const) => StmtKind::Const(self.const_decl(true)?),
            Tok::Kw(Kw::Var) => {
                self.bump();
                let name = self.value_name("variable")?;
                let ty = if self.eat_p(P::Colon) { Some(self.type_()?) } else { None };
                self.expect_p(P::Eq, "`=`")?;
                let value = self.expr()?;
                StmtKind::Var { name, ty, value }
            }
            Tok::Kw(Kw::Set) => {
                self.bump();
                let place = self.expr()?;
                if !is_place(&place) {
                    self.error(Diag::new("X0020", place.pos.line, place.pos.col, "the left side of `set` must be a variable, a field or an index"));
                }
                self.expect_p(P::Eq, "`=`")?;
                let value = self.expr()?;
                StmtKind::Set { place, value }
            }
            Tok::Kw(Kw::If) => self.if_stmt()?,
            Tok::Kw(Kw::For) => {
                self.bump();
                let first = self.loop_name()?;
                let second = if self.eat_p(P::Comma) { Some(self.loop_name()?) } else { None };
                self.expect_kw(Kw::In)?;
                let iter = self.expr()?;
                let step = if self.at_ident("step") {
                    self.bump();
                    Some(self.expr()?)
                } else {
                    None
                };
                let body = self.block()?;
                StmtKind::For(Box::new(ForLoop { label, first, second, iter, step, body }))
            }
            Tok::Kw(Kw::While) => {
                self.bump();
                let cond = self.cond()?;
                let body = self.block()?;
                StmtKind::While { label, cond, body }
            }
            Tok::Kw(Kw::Trial) => {
                self.bump();
                self.trial_depth += 1;
                let body = self.block();
                self.trial_depth -= 1;
                let body = body?;
                let otherwise = if self.at_kw(Kw::Otherwise) {
                    self.bump();
                    Some(self.block()?)
                } else {
                    None
                };
                StmtKind::Trial { body, otherwise }
            }
            Tok::Kw(Kw::Hold) => {
                self.bump();
                StmtKind::Hold(self.block()?)
            }
            Tok::Kw(Kw::During) => StmtKind::During(self.during()?),
            Tok::Kw(Kw::Return) => {
                self.bump();
                if matches!(self.peek(), Tok::NL | Tok::Eof | Tok::P(P::RBrace)) {
                    StmtKind::Return(None)
                } else {
                    StmtKind::Return(Some(self.expr()?))
                }
            }
            Tok::Kw(Kw::Break) => {
                self.bump();
                StmtKind::Break(if matches!(self.peek(), Tok::Ident(_)) { Some(self.value_name("loop label")?) } else { None })
            }
            Tok::Kw(Kw::Continue) => {
                self.bump();
                StmtKind::Continue(if matches!(self.peek(), Tok::Ident(_)) { Some(self.value_name("loop label")?) } else { None })
            }
            Tok::Kw(Kw::Require) => {
                if self.trial_depth == 0 {
                    self.error(Diag::new("X0404", pos.line, pos.col, "`require` can only be used in a `trial` block").hint("for an ordinary condition use if; for a bug in the program use assert"));
                }
                self.bump();
                StmtKind::Require(self.expr()?)
            }
            Tok::Kw(Kw::Expect) => {
                if self.test_depth == 0 {
                    self.error(
                        Diag::new("X0027", pos.line, pos.col, "`expect` can only be used in a `test` block")
                            .hint("in ordinary code check with if; in a trial block use require"),
                    );
                }
                self.bump();
                StmtKind::Expect(self.expr()?)
            }
            Tok::Kw(Kw::Wait) => {
                self.bump();
                let e = self.expr()?;
                match e.kind {
                    // `wait 膜.字段 != 旧值`：值可以不要，所以也能单独写一行。
                    ExprKind::Binary { op: BinOp::Ne, lhs, rhs } => {
                        let kind = self.wait_field(*lhs, *rhs)?;
                        StmtKind::Expr { expr: Expr { kind, pos }, undo: None }
                    }
                    _ => StmtKind::Wait(e),
                }
            }
            Tok::Kw(Kw::Provide) => {
                self.bump();
                let key = self.value_name("provided key")?;
                self.expect_p(P::Eq, "`=`")?;
                let value = self.expr()?;
                StmtKind::Provide { key, value }
            }
            Tok::Kw(Kw::Fire) => self.fire()?,
            Tok::Kw(Kw::Draft) => {
                if !tool_top {
                    self.error(Diag::new("X0403", pos.line, pos.col, "`draft` must be written directly in the body of a tool"));
                }
                self.bump();
                StmtKind::Draft(self.block()?)
            }
            Tok::Kw(Kw::Apply) => {
                if !tool_top {
                    self.error(Diag::new("X0403", pos.line, pos.col, "`apply` must be written directly in the body of a tool"));
                }
                self.bump();
                self.expect_p(P::LParen, "`(`")?;
                let binding = self.value_name("draft result")?;
                self.expect_p(P::RParen, "`)`")?;
                let body = self.block()?;
                StmtKind::Apply { binding, body }
            }
            Tok::Kw(k @ (Kw::Else | Kw::Otherwise)) => {
                self.error(
                    Diag::new("X0024", pos.line, pos.col, format!("`{}` must be on the same line as the `}}` before it", k.as_str()))
                        .hint(format!("write `}} {} {{`", k.as_str())),
                );
                return Err(());
            }
            _ => self.expr_stmt()?,
        };
        self.expect_nl()?;
        Ok(Stmt { kind, pos, resource })
    }

    pub(crate) fn cond(&mut self) -> PResult<Cond> {
        if self.eat_kw(Kw::Const) {
            let name = self.value_name("constant")?;
            self.expect_p(P::Eq, "`=`")?;
            Ok(Cond::Bind { name, value: self.expr()? })
        } else {
            Ok(Cond::Expr(self.expr()?))
        }
    }

    fn if_stmt(&mut self) -> PResult<StmtKind> {
        self.bump();
        let cond = self.cond()?;
        let body = self.block()?;
        let mut arms = vec![(cond, body)];
        let mut else_ = None;
        while self.eat_kw(Kw::Else) {
            self.longer()?;
            if self.eat_kw(Kw::If) {
                let cond = self.cond()?;
                let body = self.block()?;
                arms.push((cond, body));
            } else {
                else_ = Some(self.block()?);
                break;
            }
        }
        Ok(StmtKind::If { arms, else_ })
    }

    /// `reweave { ... }`（grammar.md 6.4）：表达式，值是 `Result[Unit, upgrade.Refused]`。块里是下面三种之一，不能混写：
    /// 一行 `replace self with 路径`；几行 `replace 键 with 路径`；几行 `insert 路径`、`retire 全名`。
    pub(crate) fn reweave_expr(&mut self) -> PResult<ExprKind> {
        self.reweaves = true;
        self.bump();
        let start = self.pos();
        let mut own: Option<Expr> = None;
        let mut deps: Vec<(Ident, Expr)> = Vec::new();
        let mut plugs: Vec<(PlugOp, Expr)> = Vec::new();
        // 一块里混写只报一次。
        let mut mixed = false;
        let mut lines = 0;
        if self.body_open()? {
            while !self.body_end()? {
                let p = self.pos();
                lines += 1;
                if self.at_ident("replace") {
                    let me = matches!(self.peek_n(1), Tok::Kw(Kw::SelfKw));
                    if (own.is_some() || me && lines > 1) && !std::mem::replace(&mut mixed, true) {
                        self.error(
                            Diag::new("X0032", p.line, p.col, "`replace self` needs a `reweave` block of its own").hint("move the other operations to another `reweave` block"),
                        );
                    }
                    if !plugs.is_empty() && !std::mem::replace(&mut mixed, true) {
                        self.replace_apart(p);
                    }
                    self.bump();
                    let key = if me {
                        self.bump();
                        None
                    } else {
                        Some(self.value_name("dependency key")?)
                    };
                    self.expect_word("with")?;
                    let path = self.expr()?;
                    match key {
                        None => own = Some(path),
                        Some(key) if deps.iter().any(|(k, _)| k.name == key.name) => self.error(
                            Diag::new("X0032", key.pos.line, key.pos.col, format!("`{}` is already replaced in this `reweave` block", key.name))
                                .hint("write one line per strand"),
                        ),
                        Some(key) => deps.push((key, path)),
                    }
                } else if self.at_ident("insert") || self.at_ident("retire") {
                    if (own.is_some() || !deps.is_empty()) && !std::mem::replace(&mut mixed, true) {
                        self.replace_apart(p);
                    }
                    let op = if self.at_ident("insert") { PlugOp::Insert } else { PlugOp::Retire };
                    self.bump();
                    plugs.push((op, self.expr()?));
                } else {
                    return self.fail("`replace`, `insert` or `retire`");
                }
                self.expect_nl()?;
            }
        }
        if lines == 0 {
            self.error(
                Diag::new("X0020", start.line, start.col, "the `reweave` block is empty")
                    .hint("to install a new version write `replace self with path` or `replace key with path`; to add a plugin `insert path`; to remove one `retire full.name`"),
            );
        }
        Ok(match own {
            Some(path) => ExprKind::Reweave(Box::new(path)),
            None if deps.is_empty() => ExprKind::Plug(plugs),
            None => ExprKind::Replace(deps),
        })
    }

    fn replace_apart(&mut self, p: Pos) {
        self.error(Diag::new("X0032", p.line, p.col, "`replace` cannot be in the same `reweave` block as `insert` or `retire`").hint("write two `reweave` blocks"));
    }

    pub(crate) fn fire(&mut self) -> PResult<StmtKind> {
        let pos = self.pos();
        self.bump();
        let action = self.expr()?;
        let compensate = if self.eat_kw(Kw::Compensate) {
            if self.at_ident("none") && matches!(self.peek_n(1), Tok::NL | Tok::Eof | Tok::Kw(Kw::After) | Tok::P(P::RBrace)) {
                self.bump();
                None
            } else {
                Some(self.expr()?)
            }
        } else {
            self.error(
                Diag::new("X0410", pos.line, pos.col, "`fire` needs `compensate`")
                    .hint("write what makes up for it when the work is rolled back; if nothing can, write compensate none"),
            );
            None
        };
        let after_quiet = if self.eat_kw(Kw::After) {
            self.expect_word("quiet")?;
            true
        } else {
            false
        };
        Ok(StmtKind::Fire { action, compensate, after_quiet, bind: None })
    }

    fn expr_stmt(&mut self) -> PResult<StmtKind> {
        let e = self.expr()?;
        if self.at_p(P::Eq) {
            self.error(
                Diag::new("X0102", e.pos.line, e.pos.col, "changing a variable needs `set`")
                    .hint("start the line with set, such as set count = count + 1; to declare a new variable use const or var")
                    .fix(Fix { line: e.pos.line, col: e.pos.col, len: 0, replace: "set ".into() }),
            );
            self.bump();
            let value = self.expr()?;
            return Ok(StmtKind::Set { place: e, value });
        }
        if self.at_p(P::RevAssign) {
            if !is_place(&e) {
                self.error(Diag::new("X0405", e.pos.line, e.pos.col, "the left side of `<~` must be a variable, a field or an index"));
            }
            self.bump();
            let value = self.expr()?;
            return Ok(StmtKind::RevAssign { place: e, value });
        }
        let undo = if self.at_kw(Kw::Undo) {
            let pos = self.pos();
            if !matches!(e.kind, ExprKind::Do(_)) {
                self.error(
                    Diag::new("X0402", pos.line, pos.col, "`undo` can only follow a call that starts with `do`")
                        .hint("write do call undo inverse_operation"),
                );
            }
            self.bump();
            Some(self.expr()?)
        } else {
            None
        };
        Ok(StmtKind::Expr { expr: e, undo })
    }
}

#[cfg(test)]
mod tests {
    use super::{is_snake, to_snake};

    #[test]
    fn suggested_names_can_be_used() {
        for (bad, good) in [("_i", "i"), ("__oldValue", "old_value"), ("userName", "user_name"), ("HTTP", "h_t_t_p")] {
            assert_eq!(to_snake(bad), good);
            assert!(is_snake(good));
        }
        assert!(!is_snake(&to_snake("_1")));
    }

    /// `lines` 是函数体里的几行，已经按函数体再缩进好。
    fn codes(lines: &[&str]) -> Vec<(String, usize)> {
        let body: String = lines.iter().map(|l| format!("    {l}\n")).collect();
        let src = format!("fn f() uses fire {{\n{body}}}\n");
        crate::parse_source(&src).diags.into_iter().map(|d| (d.code.to_string(), d.line as usize)).collect()
    }

    /// 前面报满了名字的问题，后面真正的语法错误也要留一条。
    #[test]
    fn a_syntax_error_is_never_dropped() {
        let mut lines: Vec<String> = (0..80).map(|i| format!("const A{i} = 1")).collect();
        lines.push("const b = *".into());
        let got = codes(&lines.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(got.len(), 50);
        assert_eq!(got[49], ("X0020".to_string(), 82));
    }

    /// 套得太深、连着写得太长，都报错停下，不会栈溢出；没超过的照常通过。
    #[test]
    fn nesting_and_chains_are_limited() {
        let line = |e: String| codes(&[&format!("const r = {e}")]);
        let wrap = move |a: &str, mid: &str, b: &str, n: usize| line(format!("{}{mid}{}", a.repeat(n), b.repeat(n)));
        // 测试的线程只有 2 MB 的栈，另开一根大的。
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                for (a, mid, b) in [("(", "1", ")"), ("[", "", "]"), ("-", "1", ""), ("not ", "x", ""), ("g(", "1", ")"), ("|x| ", "1", ""), ("a[", "1", "]")] {
                    assert_eq!(wrap(a, mid, b, 200), [], "{a}");
                    assert_eq!(wrap(a, mid, b, 300), [("X0034".to_string(), 2)], "{a}");
                    assert_eq!(wrap(a, mid, b, 50_000), [("X0034".to_string(), 2)], "{a}");
                }
                for x in [" + 1", ".b", "?", "(1)", " and b"] {
                    assert_eq!(wrap("", "a", x, 9_000), [], "{x}");
                    assert_eq!(wrap("", "a", x, 50_000), [("X0034".to_string(), 2)], "{x}");
                }
                // 每一层都不深，加起来太高的也不行；一条条语句、一项项列表不累加。
                let tall = format!("({})", "a".to_string() + &" + 1".repeat(4_000));
                assert_eq!(line(format!("({tall}{0}){0}", " + 1".repeat(4_000))), [("X0034".to_string(), 2)]);
                assert_eq!(line(format!("[{}]", format!("{tall}, ").repeat(5))), []);
                let deep = format!("const r: {}I64{} = 1", "List[".repeat(300), "]".repeat(300));
                assert_eq!(codes(&[&deep]), [("X0034".to_string(), 2)]);
                let mut ifs: Vec<String> = (0..300).map(|i| format!("{}if a {{", "    ".repeat(i))).collect();
                ifs.extend((0..300).rev().map(|i| format!("{}}}", "    ".repeat(i))));
                assert_eq!(codes(&ifs.iter().map(String::as_str).collect::<Vec<_>>())[0].0, "X0034");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// `together` 的一项可以是 fire；放在别的表达式里、带 `after quiet`、漏写 compensate 都要报。
    #[test]
    fn fire_in_together() {
        assert_eq!(codes(&["const r = together {", "    a: fire g(1)?", "        compensate h(it)", "    b: 2", "}"]), []);
        assert_eq!(codes(&["const r = together for x in [1] limit 2 {", "    fire g(x) compensate none", "}"]), []);
        for (item, code) in [
            ("(fire g(1) compensate none)", "X0020"),
            ("1 + fire g(1) compensate none", "X0020"),
            ("fire g(1)", "X0410"),
            ("fire g(1) compensate none after quiet", "X0031"),
        ] {
            assert_eq!(codes(&["const r = together {", &format!("    a: {item}"), "}"]), [(code.to_string(), 3)], "{item}");
        }
    }
}
