//! 把词法单元和注释组织成括号树。
//!
//! 排版只需要知道括号怎么嵌套、每对括号是什么用途、逗号把内容分成哪几项，不需要语法树。
//! 这样数字、字符串的原文和注释都不会丢。这里假定源码已经通过语法分析；
//! 遇到意料之外的结构返回 `None`，由调用者报告为格式化器的缺陷。

use std::cell::Cell;
use std::rc::Rc;

use x_syntax::lexer::{lex_fragment, Lexed};
use x_syntax::parser::is_upper_camel;
use x_syntax::token::{Comment, Kw, StrPart, Tok, Token, P};
use x_syntax::within_ends;

/// 一个词法单元在排版里的角色，决定它两边的空格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Plain,
    /// 一元 `-`、`~`。
    Unary,
    /// lambda 参数表（以及 `else |e|`）的左、右竖线。
    LambdaOpen,
    LambdaClose,
    /// 声明处的 `@`，前面空一格。
    DeclAt,
    /// 紧跟在值、名字或类型后面的 `(`、`[`。
    Postfix,
}

/// 按源码顺序排列的词法单元和注释。
#[derive(Debug, Clone, Copy)]
enum Elem {
    Tok(usize),
    Comment(usize),
}

pub struct Source {
    pub toks: Vec<Token>,
    pub comments: Vec<Comment>,
    /// 每个词法单元打印出来的写法（多行字符串和文档注释另外处理）。
    pub text: Vec<String>,
    pub role: Vec<Role>,
    /// 每条注释前面有没有空行。
    pub comment_blank: Vec<bool>,
    order: Vec<Elem>,
}

#[derive(Debug)]
pub enum Node {
    Tok(usize),
    Comment(usize),
    Group(Box<Group>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 参数表：声明和调用。
    Args,
    /// 列表字面量。
    List,
    /// 记录字面量。
    Record,
    IfValue,
    /// 分组的圆括号；内容按运算符分成几项。
    Paren,
    /// 不折的括号：类型参数、下标、模式、接收者。
    Plain,
    /// 大括号的块。
    Block,
}

#[derive(Debug)]
pub struct Group {
    pub open: usize,
    pub close: usize,
    pub kind: Kind,
    pub body: Body,
    /// 是不是折开的。建树时按源码定下必须折开的，排版时再按宽度补上。
    pub broken: Rc<Cell<bool>>,
}

#[derive(Debug)]
pub enum Body {
    Items(Items),
    Lines(Block),
}

#[derive(Debug)]
pub struct Items {
    pub items: Vec<Item>,
    /// 开括号后面同一行的注释。
    pub open_tail: Option<usize>,
    /// 最后一项之后、关括号之前独占一行的注释。
    pub dangling: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct Item {
    /// 这一项前面独占一行的注释。
    pub lead: Vec<usize>,
    /// 这一项的代码前面有没有空行。
    pub blank: bool,
    pub nodes: Vec<Node>,
    /// 这一项后面的注释；第一条可能和这一项在同一行。
    pub tail: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct Block {
    pub lines: Vec<Line>,
    pub open_tail: Option<usize>,
    /// 没有内容时也要分成两行（`match`、`together`、`reweave`）。
    pub keep_open: bool,
    /// 里面是声明（文件顶层、线体）：多行的声明之间要空一行。
    pub decls: bool,
}

#[derive(Debug)]
pub struct Line {
    pub blank: bool,
    pub kind: LineKind,
}

#[derive(Debug)]
pub enum LineKind {
    Comment(usize),
    Doc(usize),
    Code { nodes: Vec<Node>, tail: Option<usize> },
}

impl Group {
    /// 太长时能不能折开。
    pub fn breakable(&self) -> bool {
        match &self.body {
            Body::Items(b) => match self.kind {
                Kind::Args | Kind::List | Kind::Record | Kind::IfValue => !b.items.is_empty(),
                Kind::Paren => b.items.len() > 1,
                _ => false,
            },
            Body::Lines(_) => false,
        }
    }

    /// 打印出来是不是一定占多行。
    pub fn hard(&self) -> bool {
        match &self.body {
            Body::Lines(b) => b.keep_open || b.open_tail.is_some() || !b.lines.is_empty(),
            Body::Items(b) => self.broken.get() || b.items.iter().any(|i| i.nodes.iter().any(|n| n.hard())),
        }
    }
}

impl Node {
    fn hard_in(&self, src: &Source) -> bool {
        matches!(self, Node::Tok(i) if matches!(src.toks[*i].tok, Tok::MStr(_))) || self.hard()
    }

    /// 多行字符串要看词法单元才知道，见 `hard_in`；含有它的括号建树时已经标成折开。
    fn hard(&self) -> bool {
        match self {
            Node::Tok(_) => false,
            Node::Comment(_) => true,
            Node::Group(g) => g.hard(),
        }
    }
}

impl Source {
    /// `chars` 是 `lexed` 对应的源码。
    pub fn new(lexed: Lexed, chars: &[char]) -> Source {
        let Lexed { mut tokens, comments, .. } = lexed;
        for t in &mut tokens {
            if let Tok::Doc(s) = &mut t.tok {
                s.truncate(s.trim_end().len());
            }
        }
        let text = tokens
            .iter()
            .map(|t| match &t.tok {
                Tok::NL | Tok::Eof | Tok::MStr(_) | Tok::Doc(_) => String::new(),
                Tok::Str(parts) if parts.iter().any(|p| matches!(p, StrPart::Interp { .. })) => string_text(&chars[t.start..t.end]),
                _ => chars[t.start..t.end].iter().collect(),
            })
            .collect();
        let role = roles(&tokens);
        let mut order: Vec<Elem> = Vec::with_capacity(tokens.len() + comments.len());
        let mut c = 0;
        for (i, t) in tokens.iter().enumerate() {
            while c < comments.len() && (comments[c].line, comments[c].col) < (t.line, t.col) {
                order.push(Elem::Comment(c));
                c += 1;
            }
            order.push(Elem::Tok(i));
        }
        order.extend((c..comments.len()).map(Elem::Comment));
        let mut comment_blank = vec![false; comments.len()];
        let mut last = 0;
        for e in &order {
            match e {
                Elem::Comment(c) => {
                    comment_blank[*c] = comments[*c].line > last + 1;
                    last = comments[*c].line;
                }
                Elem::Tok(i) if !matches!(tokens[*i].tok, Tok::NL | Tok::Eof) => last = end_line(&tokens[*i]),
                Elem::Tok(_) => {}
            }
        }
        Source { toks: tokens, comments, text, role, comment_blank, order }
    }

    /// 整个文件，当作一个没有大括号的块。
    pub fn file(&self) -> Option<Block> {
        let mut b = Builder { s: self, p: 0, last_line: 0 };
        let lines = b.lines(false)?;
        matches!(b.peek_tok(), None | Some(Tok::Eof)).then_some(Block { lines, decls: true, ..Block::default() })
    }

    /// 插值里的表达式：只有一行。
    fn fragment(&self) -> Option<Vec<Node>> {
        let mut b = Builder { s: self, p: 0, last_line: 0 };
        let nodes = b.code_line(false, true)?;
        (matches!(b.peek_tok(), None | Some(Tok::Eof)) && !nodes.iter().any(|n| n.hard_in(self))).then_some(nodes)
    }
}

/// 词法单元结束在哪一行。
fn end_line(t: &Token) -> u32 {
    t.cont_lines.last().map_or(t.line, |l| l.0)
}

/// 整理字符串里每处插值的空格，其余部分原样保留。
fn string_text(raw: &[char]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] != '\\' || i + 1 >= raw.len() {
            out.push(raw[i]);
            i += 1;
            continue;
        }
        out.push('\\');
        out.push(raw[i + 1]);
        i += 2;
        if raw[i - 1] != '{' {
            continue;
        }
        let start = i;
        let mut depth = 0;
        while i < raw.len() && !(raw[i] == '}' && depth == 0) {
            match raw[i] {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let inner: String = raw[start..i].iter().collect();
        out.push_str(&interpolation(&inner).unwrap_or(inner));
    }
    out
}

fn interpolation(inner: &str) -> Option<String> {
    let lexed = lex_fragment(inner, 1, 1);
    if !lexed.diags.is_empty() || !lexed.comments.is_empty() {
        return None;
    }
    let chars: Vec<char> = inner.chars().collect();
    let src = Source::new(lexed, &chars);
    let nodes = src.fragment()?;
    let text = crate::print::inline(&src, &nodes);
    (!text.is_empty() && !text.contains(['\n', '"'])).then_some(text)
}

/// 这个词法单元是不是一个值、名字或类型的结尾：后面的 `(`、`[` 是后缀，`-` 是减号，`|` 是并列。
fn ends_value(t: &Tok) -> bool {
    matches!(
        t,
        Tok::Ident(_)
            | Tok::Int(_)
            | Tok::Float(_)
            | Tok::Qty { .. }
            | Tok::Str(_)
            | Tok::Char(_)
            | Tok::MStr(_)
            | Tok::Kw(Kw::SelfKw | Kw::True | Kw::False)
            | Tok::P(P::RParen | P::RBracket | P::RBrace | P::Question)
    )
}

fn roles(toks: &[Token]) -> Vec<Role> {
    let mut out = vec![Role::Plain; toks.len()];
    // 前一个词法单元是不是值的结尾。
    let mut end = false;
    let mut in_lambda = false;
    // 这一行是带版本号的声明，并且还没读到它的 `{` 或 `=`；`depth` 是这一行里括号的层数。
    let mut decl = false;
    let mut depth = 0i32;
    let mut line_start = true;
    for (i, t) in toks.iter().enumerate() {
        if line_start && !matches!(t.tok, Tok::NL | Tok::Doc(_) | Tok::Kw(Kw::Pub)) {
            decl = matches!(t.tok, Tok::Kw(Kw::Strand | Kw::Interface | Kw::Record | Kw::Membrane | Kw::Keep));
            depth = 0;
            line_start = false;
        }
        let mut now_end = ends_value(&t.tok);
        match &t.tok {
            Tok::NL | Tok::Doc(_) => {
                line_start = true;
                in_lambda = false;
            }
            // 上下文词：前面已经是一个值，这里又来一个名字，那它就不是值的一部分。
            Tok::Ident(w) if end && matches!(w.as_str(), "limit" | "with" | "len") => {
                now_end = toks.get(i + 1).is_some_and(|n| n.tok == Tok::P(P::LParen)) && !matches!(toks[i - 1].tok, Tok::Ident(_));
            }
            Tok::Kw(Kw::Apply | Kw::Backward) => now_end = true,
            Tok::P(P::Minus | P::Tilde) if !end => out[i] = Role::Unary,
            Tok::P(P::Pipe) => {
                if in_lambda {
                    out[i] = Role::LambdaClose;
                    in_lambda = false;
                } else if !end {
                    out[i] = Role::LambdaOpen;
                    in_lambda = true;
                }
            }
            Tok::P(P::At) if decl && depth == 0 => out[i] = Role::DeclAt,
            Tok::P(P::Eq) => decl = false,
            Tok::P(p @ (P::LParen | P::LBracket | P::LBrace)) => {
                if end && *p != P::LBrace {
                    out[i] = Role::Postfix;
                }
                if *p == P::LBrace {
                    decl = false;
                }
                depth += 1;
            }
            Tok::P(P::RParen | P::RBracket | P::RBrace) => depth -= 1,
            _ => {}
        }
        end = now_end;
    }
    out
}

struct Builder<'a> {
    s: &'a Source,
    p: usize,
    /// 上一个词法单元或注释结束在哪一行，用来判断有没有空行。
    last_line: u32,
}

/// 读一串节点时记住的上下文，用来判断 `{` 和 `(` 的用途。
#[derive(Default)]
struct Ctx {
    /// 这一行是声明，它的 `{` 还没读到。
    header: Option<Kw>,
    /// 正在读 `match` 分支的模式部分。
    pattern: bool,
    /// 已经读到、还没遇到块的 `match`、`together`、`reweave`。
    pending: Vec<Kw>,
    // 同一个 if 表达式的各分支共用一个折行标志。条件里可以再套 if。
    branches: Vec<Rc<Cell<bool>>>,
}

impl Builder<'_> {
    fn peek(&self) -> Option<Elem> {
        self.s.order.get(self.p).copied()
    }

    fn peek_tok(&self) -> Option<&Tok> {
        match self.peek()? {
            Elem::Tok(i) => Some(&self.s.toks[i].tok),
            Elem::Comment(_) => None,
        }
    }

    fn line_of(&self, e: Elem) -> u32 {
        match e {
            Elem::Tok(i) => self.s.toks[i].line,
            Elem::Comment(c) => self.s.comments[c].line,
        }
    }

    fn bump(&mut self) {
        match self.peek() {
            Some(Elem::Tok(i)) => {
                let t = &self.s.toks[i];
                if !matches!(t.tok, Tok::NL | Tok::Eof) {
                    self.last_line = end_line(t);
                }
            }
            Some(Elem::Comment(c)) => self.last_line = self.s.comments[c].line,
            None => return,
        }
        self.p += 1;
    }

    /// 下一个元素前面有没有空行。
    fn blank_before(&self, e: Elem) -> bool {
        self.line_of(e) > self.last_line + 1
    }

    /// 开括号后面同一行的注释。
    fn open_tail(&mut self) -> Option<usize> {
        match self.peek() {
            Some(Elem::Comment(c)) if !self.s.comments[c].own_line => {
                self.bump();
                Some(c)
            }
            _ => None,
        }
    }

    /// 读一个块里的各行，停在 `}` 或文件结尾之前。`arms`：这是 `match` 的块。
    fn lines(&mut self, arms: bool) -> Option<Vec<Line>> {
        let mut out = Vec::new();
        loop {
            let Some(e) = self.peek() else { return Some(out) };
            let blank = self.blank_before(e);
            let kind = match e {
                Elem::Comment(c) => {
                    self.bump();
                    LineKind::Comment(c)
                }
                Elem::Tok(i) => match &self.s.toks[i].tok {
                    Tok::NL => {
                        self.bump();
                        continue;
                    }
                    Tok::Eof | Tok::P(P::RBrace) => return Some(out),
                    Tok::Doc(_) => {
                        self.bump();
                        LineKind::Doc(i)
                    }
                    _ => {
                        let mut nodes = self.code_line(arms, false)?;
                        let tail = match nodes.last() {
                            Some(Node::Comment(c)) => Some(*c),
                            _ => None,
                        };
                        if tail.is_some() {
                            nodes.pop();
                        }
                        LineKind::Code { nodes, tail }
                    }
                },
            };
            out.push(Line { blank, kind });
        }
    }

    /// 读一个逻辑行，连同结尾的 `NL`。
    fn code_line(&mut self, arm: bool, fragment: bool) -> Option<Vec<Node>> {
        let mut ctx = Ctx { pattern: arm, ..Ctx::default() };
        let mut k = self.p;
        while let Some(Elem::Tok(i)) = self.s.order.get(k) {
            match &self.s.toks[*i].tok {
                Tok::Kw(Kw::Pub) => k += 1,
                Tok::Kw(w @ (Kw::Fn | Kw::Act | Kw::Tool | Kw::Record | Kw::Choice | Kw::Strand | Kw::Interface | Kw::Membrane | Kw::During | Kw::Migrate)) => {
                    ctx.header = Some(*w);
                    break;
                }
                _ => break,
            }
        }
        let mut out = Vec::new();
        loop {
            match self.peek_tok() {
                Some(Tok::NL) => {
                    self.bump();
                    return Some(out);
                }
                Some(Tok::Eof | Tok::P(P::RBrace)) => return Some(out),
                _ => {}
            }
            if self.peek().is_none() {
                return Some(out);
            }
            out.push(self.node(&mut ctx, !fragment && out.is_empty())?);
        }
    }

    fn node(&mut self, ctx: &mut Ctx, line_start: bool) -> Option<Node> {
        let i = match self.peek()? {
            Elem::Comment(c) => {
                self.bump();
                return Some(Node::Comment(c));
            }
            Elem::Tok(i) => i,
        };
        match &self.s.toks[i].tok {
            Tok::P(P::LBrace) => {
                let record = ctx.header.is_none() && self.record_name(i);
                if record {
                    return self.items(i, Kind::Record);
                }
                let header = ctx.header.take();
                let owner = ctx.pending.pop();
                if matches!(owner, Some(Kw::If | Kw::Else)) {
                    let Node::Group(mut g) = self.items(i, Kind::IfValue)? else { return None };
                    let flag = ctx.branches.last()?;
                    if g.broken.get() {
                        flag.set(true);
                    }
                    g.broken = flag.clone();
                    if owner == Some(Kw::Else) {
                        ctx.branches.pop();
                    } else {
                        let next = if self.s.toks.get(g.close + 2).is_some_and(|t| t.tok == Tok::Kw(Kw::If)) { Kw::If } else { Kw::Else };
                        ctx.pending.push(next);
                    }
                    return Some(Node::Group(g));
                }
                self.block(i, owner, header == Some(Kw::Strand))
            }
            Tok::P(P::LParen) => {
                let before = i.checked_sub(1).map(|k| &self.s.toks[k].tok);
                let kind = match self.s.role[i] {
                    Role::Postfix if ctx.pattern || matches!(before, Some(Tok::Kw(_))) => Kind::Plain,
                    Role::Postfix => Kind::Args,
                    _ if before == Some(&Tok::Kw(Kw::Fn)) => Kind::Plain,
                    _ => Kind::Paren,
                };
                self.items(i, kind)
            }
            Tok::P(P::LBracket) => self.items(i, if self.s.role[i] == Role::Postfix { Kind::Plain } else { Kind::List }),
            Tok::P(P::RParen | P::RBracket | P::RBrace) | Tok::NL | Tok::Eof | Tok::Doc(_) => None,
            t => {
                match t {
                    // 签名里的 `uses reweave` 是效应，后面的 `{` 是函数体。
                    Tok::Kw(Kw::Reweave) if self.in_uses(i) => {}
                    Tok::Kw(w @ (Kw::Match | Kw::Together | Kw::Reweave)) => ctx.pending.push(*w),
                    Tok::Kw(Kw::If) if !line_start && !ctx.pattern
                        && !i.checked_sub(1).is_some_and(|j| self.s.toks[j].tok == Tok::Kw(Kw::Else)) => {
                        ctx.pending.push(Kw::If);
                        ctx.branches.push(Rc::default());
                    }
                    Tok::P(P::FatArrow) => ctx.pattern = false,
                    _ => {}
                }
                self.bump();
                Some(Node::Tok(i))
            }
        }
    }

    /// `{`（第 `i` 个记号）前面是不是记录的名字：`名字 { . 名字 }`，最后一段是 UpperCamel，判断方法和语法分析一致。
    /// `0.D {`、`f().D {` 是取字段，后面的 `{` 是块。
    fn record_name(&self, i: usize) -> bool {
        let tok = |back: usize| i.checked_sub(back).map(|k| &self.s.toks[k].tok);
        let mut back = 1;
        if !matches!(tok(back), Some(Tok::Ident(n)) if is_upper_camel(n)) {
            return false;
        }
        while tok(back + 1) == Some(&Tok::P(P::Dot)) {
            back += 2;
            if !matches!(tok(back), Some(Tok::Ident(_))) {
                return false;
            }
        }
        true
    }

    /// 第 `i` 个记号是不是 `uses` 后面列出的效应。
    fn in_uses(&self, mut i: usize) -> bool {
        while let Some(k) = i.checked_sub(1) {
            match &self.s.toks[k].tok {
                Tok::Kw(Kw::Uses) => return true,
                Tok::P(P::Comma) | Tok::Kw(Kw::Pay | Kw::Fire | Kw::Reweave) => i = k,
                _ => return false,
            }
        }
        false
    }

    fn block(&mut self, open: usize, owner: Option<Kw>, decls: bool) -> Option<Node> {
        self.bump();
        let open_tail = self.open_tail();
        let lines = self.lines(owner == Some(Kw::Match))?;
        let close = self.close(P::RBrace)?;
        let body = Body::Lines(Block { lines, open_tail, keep_open: owner.is_some(), decls });
        Some(Node::Group(Box::new(Group { open, close, kind: Kind::Block, body, broken: Rc::default() })))
    }

    fn close(&mut self, p: P) -> Option<usize> {
        let Some(Elem::Tok(i)) = self.peek() else { return None };
        if self.s.toks[i].tok != Tok::P(p) {
            return None;
        }
        self.bump();
        Some(i)
    }

    fn items(&mut self, open: usize, kind: Kind) -> Option<Node> {
        let open_line = self.s.toks[open].line;
        let closer = match self.s.toks[open].tok {
            Tok::P(P::LParen) => P::RParen,
            Tok::P(P::LBracket) => P::RBracket,
            _ => P::RBrace,
        };
        self.bump();
        let open_tail = self.open_tail();
        // 记录字面量里的换行会产生 NL，圆括号、方括号里的不会。
        while self.peek_tok() == Some(&Tok::NL) {
            self.bump();
        }
        let author_break = self.peek().is_some_and(|e| self.line_of(e) > open_line);
        let mut items: Vec<Item> = Vec::new();
        let mut cur = Item::default();
        let mut ctx = Ctx::default();
        let mut within = false;
        let mut lambda = false;
        let close = loop {
            let e = self.peek()?;
            let blank = self.blank_before(e);
            match e {
                Elem::Comment(c) if cur.nodes.is_empty() => {
                    self.bump();
                    match items.last_mut() {
                        Some(last) if !self.s.comments[c].own_line && cur.lead.is_empty() => last.tail.push(c),
                        _ => cur.lead.push(c),
                    }
                }
                Elem::Tok(i) if self.s.toks[i].tok == Tok::NL => self.bump(),
                Elem::Tok(i) if self.s.toks[i].tok == Tok::P(closer) => {
                    self.bump();
                    break i;
                }
                Elem::Tok(i) if self.s.toks[i].tok == Tok::P(P::Comma) && !lambda && self.separates(i, kind, within) => {
                    self.bump();
                    items.push(finish(std::mem::take(&mut cur)));
                    (ctx, within) = (Ctx::default(), false);
                }
                _ => {
                    if cur.nodes.is_empty() {
                        cur.blank = blank;
                    }
                    let n = self.node(&mut ctx, false)?;
                    if let Node::Tok(i) = n {
                        within |= self.s.toks[i].tok == Tok::Kw(Kw::Within);
                        // lambda 参数之间的逗号不隔开外面的项。
                        lambda = self.s.role[i] == Role::LambdaOpen || (lambda && self.s.role[i] != Role::LambdaClose);
                    }
                    cur.nodes.push(n);
                }
            }
        };
        let mut dangling = Vec::new();
        if cur.nodes.is_empty() {
            dangling = cur.lead;
        } else if kind == Kind::Paren {
            items = self.split_ops(cur);
        } else {
            items.push(finish(cur));
        }
        let body = Items { items, open_tail, dangling };
        let broken = Rc::new(Cell::new(self.must_break(kind, &body, author_break)));
        Some(Node::Group(Box::new(Group { open, close, kind, body: Body::Items(body), broken })))
    }

    /// 逗号 `i` 是不是把两项隔开。分组的圆括号里只有 `within` 的预算会用到逗号；
    /// 其他括号里，一项写了 `within` 之后，逗号可能属于预算，判断方法和语法分析一致。
    fn separates(&self, i: usize, kind: Kind, within: bool) -> bool {
        kind != Kind::Paren && (!within || within_ends(&self.s.toks[i + 1].tok, self.s.toks.get(i + 2).map_or(&Tok::Eof, |t| &t.tok)))
    }

    /// 分组的圆括号：按最外层的运算符分成几项，运算符归后一项。
    fn split_ops(&self, whole: Item) -> Vec<Item> {
        let tok = |n: &Node| match n {
            Node::Tok(i) => Some((&self.s.toks[*i].tok, self.s.role[*i])),
            _ => None,
        };
        let has = |f: &dyn Fn(&Tok, Role) -> bool| whole.nodes.iter().any(|n| tok(n).is_some_and(|(t, r)| f(t, r)));
        let logic = |t: &Tok, _: Role| matches!(t, Tok::Kw(Kw::And | Kw::Or));
        let arith = |t: &Tok, r: Role| r != Role::Unary && matches!(t, Tok::P(P::Plus | P::Minus | P::Star | P::Slash | P::Percent | P::Amp | P::Pipe | P::Caret | P::Shl | P::Shr));
        let other = |t: &Tok, r: Role| {
            r == Role::LambdaOpen
                || matches!(t, Tok::Kw(Kw::Within))
                || matches!(t, Tok::P(P::EqEq | P::NotEq | P::Lt | P::Le | P::Gt | P::Ge | P::DotDot | P::DotDotEq))
        };
        let lambda_first = whole.nodes.iter().find_map(tok).is_some_and(|(_, r)| r == Role::LambdaOpen);
        let at: &dyn Fn(&Tok, Role) -> bool = if lambda_first {
            &|_, _| false
        } else if has(&logic) {
            &logic
        } else if has(&other) {
            &|_, _| false
        } else {
            &arith
        };
        let mut out = Vec::new();
        let mut cur = Item { lead: whole.lead, blank: whole.blank, ..Item::default() };
        for n in whole.nodes {
            if !cur.nodes.is_empty() && tok(&n).is_some_and(|(t, r)| at(t, r)) {
                out.push(finish(std::mem::take(&mut cur)));
            }
            cur.nodes.push(n);
        }
        out.push(finish(cur));
        out
    }

    fn must_break(&self, kind: Kind, b: &Items, author_break: bool) -> bool {
        let comments = b.open_tail.is_some()
            || !b.dangling.is_empty()
            || b.items.iter().any(|i| !i.lead.is_empty() || !i.tail.is_empty() || i.nodes.iter().any(|n| matches!(n, Node::Comment(_))));
        if comments {
            return true;
        }
        let Some((last, rest)) = b.items.split_last() else { return false };
        let can = match kind {
            Kind::Args | Kind::List | Kind::Record | Kind::IfValue => true,
            Kind::Paren => !rest.is_empty(),
            _ => false,
        };
        if can && author_break {
            return true;
        }
        // 下标、类型参数的括号，和里面只有一项的圆括号，自己不折：里面的括号折开了，它也不动，不然再整理一遍又会变。
        let still = kind == Kind::Plain || (kind == Kind::Paren && rest.is_empty());
        let text = |n: &&Node| matches!(n, Node::Tok(i) if matches!(self.s.toks[*i].tok, Tok::MStr(_)));
        let hard = |i: &Item| i.nodes.iter().filter(|n| if still { text(n) } else { n.hard_in(self.s) }).count();
        // 最后一项里恰好有一对括号占多行：外层的括号跟着它走，自己不折。
        let hugs = !matches!(kind, Kind::Record | Kind::IfValue) && !still && hard(last) == 1 && last.nodes.iter().any(|n| matches!(n, Node::Group(g) if g.hard()));
        rest.iter().any(|i| hard(i) > 0) || (hard(last) > 0 && !hugs)
    }
}

/// 一项读完：把末尾的注释移到 `tail`。
fn finish(mut item: Item) -> Item {
    let n = item.nodes.iter().rposition(|n| !matches!(n, Node::Comment(_))).map_or(0, |k| k + 1);
    for c in item.nodes.drain(n..) {
        if let Node::Comment(c) = c {
            item.tail.push(c);
        }
    }
    item
}
