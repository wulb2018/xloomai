//! 把括号树排成文字（spec/format.md 第 2–5 节）。
//!
//! 一个逻辑行、或者折开的括号里的一项，叫一个"行主"。排一个行主分两步：先量宽度，
//! 太长就把最宽的那对括号标成折开，直到放得下或者没有可折的；再打印。
//! 量宽度和打印走同一段代码（`Flow`），只是接收结果的一方不同，所以两者不会不一致。

use x_syntax::token::{Kw, Tok, P};

use crate::tree::{Block, Body, Group, Item, Items, Kind, LineKind, Node, Role, Source};

/// 一行最多多少个字符。
pub const WIDTH: usize = 100;

const INDENT: &str = "    ";

/// 接收排版结果的一方。
trait Sink<'t> {
    fn text(&mut self, s: &str);
    /// 换行，并缩进 `level` 层。
    fn newline(&mut self, level: usize);
    /// 注释：不计入宽度。
    fn comment(&mut self, s: &str);
    /// 一对没有折开的括号，从开括号之后到关括号之后。
    fn enter(&mut self, g: &'t Group);
    fn leave(&mut self, g: &'t Group);
    /// 占多行的内容（块，或者折开的各项），夹在开括号和关括号之间。`base` 是括号所在行的层数。
    fn body(&mut self, g: &'t Group, base: usize);
}

struct Flow<'s, 't, S> {
    s: &'s Source,
    sink: &'s mut S,
    /// 行主的缩进层数。
    base: usize,
    /// 当前这一行的缩进层数。
    level: usize,
    /// 这一行还没有打印过东西。
    fresh: bool,
    prev: Option<usize>,
    /// 下一个词法单元紧跟前面的内容，不看空格规则。
    glue: bool,
    /// 打印下一个词法单元之前先换行，缩进到这么多层。
    pending: Option<usize>,
    tree: std::marker::PhantomData<&'t ()>,
}

impl<'s, 't, S: Sink<'t>> Flow<'s, 't, S> {
    fn new(s: &'s Source, sink: &'s mut S, base: usize) -> Self {
        Flow { s, sink, base, level: base, fresh: true, prev: None, glue: false, pending: None, tree: std::marker::PhantomData }
    }

    fn newline(&mut self, level: usize) {
        self.pending = None;
        if !self.fresh {
            self.sink.newline(level);
            self.level = level;
            self.fresh = true;
        }
    }

    fn token(&mut self, i: usize) {
        if let Some(l) = self.pending {
            self.newline(l);
        }
        if !self.fresh && !self.glue && self.prev.is_some_and(|p| space(self.s, p, i)) {
            self.sink.text(" ");
        }
        self.sink.text(&self.s.text[i]);
        (self.fresh, self.glue, self.prev) = (false, false, Some(i));
    }

    /// 关括号：前面从不空格。
    fn close(&mut self, i: usize) {
        self.glue = true;
        self.token(i);
    }

    fn raw(&mut self, s: &str) {
        self.sink.text(s);
        self.glue = true;
    }

    /// `base`：这一串里折开的括号，内容缩进到 `base + 1` 层，关括号缩进到 `base` 层。
    fn nodes(&mut self, nodes: &'t [Node], base: usize) {
        let mut continued = false;
        for n in nodes {
            match n {
                Node::Tok(i) => match &self.s.toks[*i].tok {
                    Tok::MStr(text) => {
                        self.newline(self.base + 1);
                        for (k, line) in text.split('\n').enumerate() {
                            if k > 0 {
                                self.sink.newline(self.level);
                            }
                            self.sink.text("\\\\");
                            self.sink.text(line);
                        }
                        (self.fresh, self.prev, self.pending) = (false, Some(*i), Some(self.base + 1));
                    }
                    Tok::Kw(Kw::Compensate | Kw::After) => {
                        self.newline(self.base + 1);
                        continued = true;
                        self.token(*i);
                    }
                    _ => self.token(*i),
                },
                Node::Comment(c) => {
                    let c = &self.s.comments[*c];
                    if c.own_line {
                        self.newline(self.base + 1);
                    } else {
                        self.sink.comment(" ");
                    }
                    self.sink.comment(&c.text);
                    (self.fresh, self.pending) = (false, Some(self.base + 1));
                }
                // 续接行里折开的圆括号跟着续接行缩进；大括号的缩进由布局规则定死，不能多缩进。
                Node::Group(g) => self.group(g, base + usize::from(continued && !braces(g))),
            }
        }
    }

    fn group(&mut self, g: &'t Group, base: usize) {
        self.token(g.open);
        let multi = match &g.body {
            Body::Lines(_) => g.hard(),
            Body::Items(_) => g.broken.get(),
        };
        if multi {
            self.sink.body(g, base);
            self.fresh = false;
            self.newline(base);
            self.token(g.close);
            return;
        }
        self.sink.enter(g);
        if let Body::Items(b) = &g.body {
            let pad = matches!(g.kind, Kind::Record | Kind::IfValue) && !b.items.is_empty();
            self.raw(if pad { " " } else { "" });
            for (k, item) in b.items.iter().enumerate() {
                if k > 0 && g.kind != Kind::Paren {
                    self.raw(", ");
                }
                self.nodes(&item.nodes, base);
            }
            if pad {
                self.raw(" ");
            }
        }
        self.close(g.close);
        self.sink.leave(g);
    }
}

fn braces(g: &Group) -> bool {
    matches!(g.kind, Kind::Block | Kind::Record | Kind::IfValue)
}

/// 同一行里相邻的两个词法单元之间要不要空格（spec/format.md 第 4 节）。
fn space(s: &Source, a: usize, b: usize) -> bool {
    let (ta, tb) = (&s.toks[a].tok, &s.toks[b].tok);
    if matches!((ta, tb), (Tok::P(P::DotDot), Tok::P(P::RBrace))) {
        return true;
    }
    if matches!(ta, Tok::P(P::LParen | P::LBracket | P::Dot | P::At | P::DotDot | P::DotDotEq))
        || matches!(s.role[a], Role::Unary | Role::LambdaOpen)
    {
        return false;
    }
    // 模式里的 `[first, ..rest]`、`Point { x, .. }`。
    if matches!((ta, tb), (Tok::P(P::Comma | P::LBrace), Tok::P(P::DotDot))) {
        return true;
    }
    match tb {
        Tok::P(P::Comma | P::Colon | P::Dot | P::RParen | P::RBracket | P::DotDot | P::DotDotEq) => false,
        Tok::P(P::Question) => matches!(s.toks.get(b + 1).map(|t| &t.tok), Some(Tok::Str(_))),
        Tok::P(P::At) => s.role[b] == Role::DeclAt,
        Tok::P(P::LParen | P::LBracket) => s.role[b] != Role::Postfix,
        Tok::P(P::Pipe) => s.role[b] != Role::LambdaClose,
        _ => true,
    }
}

/// 量宽度：找出第一行放不下、又有括号可折的，记下其中最宽的那对括号。
struct Measure<'t> {
    col: usize,
    /// 这一行里能折的最外层括号和它的宽度。
    seen: Vec<(&'t Group, usize)>,
    /// 还没读到关括号的那一对，以及它开始的位置。
    open: Option<(&'t Group, usize)>,
    pick: Option<&'t Group>,
}

impl Measure<'_> {
    fn end_line(&mut self) {
        if let Some((g, start)) = self.open.take() {
            self.seen.push((g, self.col - start));
        }
        if self.col > WIDTH && self.pick.is_none() {
            let widest = self.seen.iter().map(|x| x.1).max();
            self.pick = self.seen.iter().find(|x| Some(x.1) == widest).map(|x| x.0);
        }
        self.seen.clear();
    }
}

impl<'t> Sink<'t> for Measure<'t> {
    fn text(&mut self, s: &str) {
        self.col += s.chars().count();
    }

    fn newline(&mut self, level: usize) {
        self.end_line();
        self.col = level * INDENT.len();
    }

    fn comment(&mut self, _: &str) {}

    fn enter(&mut self, g: &'t Group) {
        if self.open.is_none() && g.breakable() {
            self.open = Some((g, self.col));
        }
    }

    fn leave(&mut self, g: &'t Group) {
        if let Some((o, start)) = self.open {
            if std::ptr::eq(o, g) {
                self.seen.push((g, self.col - start));
                self.open = None;
            }
        }
    }

    fn body(&mut self, _: &'t Group, _: usize) {}
}

/// 决定一个行主里哪些括号要折开。`tail` 是这一行后面还要打印的字符数（逗号）。
fn fit(s: &Source, nodes: &[Node], base: usize, tail: usize) {
    loop {
        let mut m = Measure { col: base * INDENT.len(), seen: Vec::new(), open: None, pick: None };
        Flow::new(s, &mut m, base).nodes(nodes, base);
        m.col += tail;
        m.end_line();
        match m.pick {
            Some(g) => g.broken.set(true),
            None => return,
        }
    }
}

struct Writer<'s> {
    s: &'s Source,
    out: String,
}

impl<'t> Sink<'t> for Writer<'_> {
    fn text(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn newline(&mut self, level: usize) {
        self.out.push('\n');
        self.out.push_str(&INDENT.repeat(level));
    }

    fn comment(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn enter(&mut self, _: &'t Group) {}

    fn leave(&mut self, _: &'t Group) {}

    fn body(&mut self, g: &'t Group, base: usize) {
        let open_tail = match &g.body {
            Body::Lines(b) => b.open_tail,
            Body::Items(b) => b.open_tail,
        };
        if let Some(c) = open_tail {
            self.trailing(c);
        }
        match &g.body {
            Body::Lines(b) if b.lines.is_empty() => {}
            Body::Lines(b) => {
                self.out.push('\n');
                self.out.push_str(&block(self.s, b, base + 1));
            }
            Body::Items(b) => self.items(g.kind, b, base + 1),
        }
    }
}

impl Writer<'_> {
    /// 行尾的注释。
    fn trailing(&mut self, c: usize) {
        self.out.push(' ');
        self.out.push_str(&self.s.comments[c].text);
    }

    /// 独占一行的注释。`first`：它是括号里的第一样东西，前面不空行。
    fn own_line(&mut self, c: usize, level: usize, first: bool) {
        if self.s.comment_blank[c] && !first {
            self.out.push('\n');
        }
        Sink::newline(self, level);
        self.out.push_str(&self.s.comments[c].text);
    }

    /// 折开的各项，每项一行。
    fn items(&mut self, kind: Kind, b: &Items, level: usize) {
        if kind == Kind::List && numeric(self.s, b) {
            return self.fill(b, level);
        }
        for (k, item) in b.items.iter().enumerate() {
            let last = k + 1 == b.items.len();
            for (j, c) in item.lead.iter().enumerate() {
                self.own_line(*c, level, k + j == 0);
            }
            if item.blank && k + item.lead.len() > 0 {
                self.out.push('\n');
            }
            let multi_str = matches!(item.nodes.last(), Some(Node::Tok(i)) if matches!(self.s.toks[*i].tok, Tok::MStr(_)));
            let comma = match kind {
                Kind::Paren | Kind::Block | Kind::IfValue => false,
                Kind::Plain => !last,
                _ => !last || !multi_str,
            };
            fit(self.s, &item.nodes, level, usize::from(comma));
            Sink::newline(self, level);
            Flow::new(self.s, self, level).nodes(&item.nodes, level);
            if comma {
                if multi_str {
                    Sink::newline(self, level);
                }
                self.out.push(',');
            }
            for (j, c) in item.tail.iter().enumerate() {
                if j == 0 && !self.s.comments[*c].own_line && (comma || !multi_str) {
                    self.trailing(*c);
                } else {
                    self.own_line(*c, level, false);
                }
            }
        }
        for (j, c) in b.dangling.iter().enumerate() {
            self.own_line(*c, level, b.items.len() + j == 0);
        }
    }

    /// 全是数字、字符的列表：把每一行填满。
    fn fill(&mut self, b: &Items, level: usize) {
        let mut col = usize::MAX;
        for item in &b.items {
            let text = inline(self.s, &item.nodes);
            let n = text.chars().count() + 1;
            if col.saturating_add(1 + n) > WIDTH {
                Sink::newline(self, level);
                col = level * INDENT.len();
            } else {
                self.out.push(' ');
                col += 1;
            }
            self.out.push_str(&text);
            self.out.push(',');
            col += n;
        }
    }
}

fn numeric(s: &Source, b: &Items) -> bool {
    let one = |i: &Item| {
        let toks = match i.nodes.as_slice() {
            [Node::Tok(minus), rest @ ..] if s.role[*minus] == Role::Unary => rest,
            all => all,
        };
        let literal = matches!(toks, [Node::Tok(t)] if matches!(s.toks[*t].tok, Tok::Int(_) | Tok::Float(_) | Tok::Qty { .. } | Tok::Char(_)));
        literal && i.lead.is_empty() && i.tail.is_empty()
    };
    !b.items.is_empty() && b.open_tail.is_none() && b.dangling.is_empty() && b.items.iter().all(one)
}

/// 写成一行，不考虑宽度。
pub fn inline(s: &Source, nodes: &[Node]) -> String {
    let mut w = Writer { s, out: String::new() };
    Flow::new(s, &mut w, 0).nodes(nodes, 0);
    w.out
}

/// 排好的一行（可能占多行），用来决定声明之间的空行。
struct Piece {
    blank: bool,
    /// 是代码，不是注释。
    code: bool,
    doc: bool,
    is_use: bool,
    text: String,
}

/// 一个块里的各行，每行带缩进，末尾没有换行。
pub fn block(s: &Source, b: &Block, level: usize) -> String {
    let mut pieces: Vec<Piece> = Vec::with_capacity(b.lines.len());
    for l in &b.lines {
        let mut w = Writer { s, out: INDENT.repeat(level) };
        let (mut code, mut doc, mut is_use) = (false, false, false);
        match &l.kind {
            LineKind::Comment(c) => w.out.push_str(&s.comments[*c].text),
            LineKind::Doc(i) => {
                doc = true;
                w.out.push_str("///");
                if let Tok::Doc(t) = &s.toks[*i].tok {
                    if !t.is_empty() {
                        w.out.push(' ');
                        w.out.push_str(t);
                    }
                }
            }
            LineKind::Code { nodes, tail } => {
                code = true;
                is_use = matches!(nodes.first(), Some(Node::Tok(i)) if s.toks[*i].tok == Tok::Kw(Kw::Use));
                fit(s, nodes, level, 0);
                Flow::new(s, &mut w, level).nodes(nodes, level);
                if let Some(c) = tail {
                    w.trailing(*c);
                }
            }
        }
        let after_doc = pieces.last().is_some_and(|p| p.doc);
        pieces.push(Piece { blank: l.blank && !pieces.is_empty() && !after_doc, code, doc, is_use, text: w.out });
    }
    if b.decls {
        separate(&mut pieces);
    }
    let mut out = String::new();
    for (k, p) in pieces.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        if p.blank {
            out.push('\n');
        }
        out.push_str(&p.text);
    }
    out
}

/// 相邻的两个声明只要有一个占多行，中间就空一行；`use` 和后面的声明之间也空一行。
fn separate(pieces: &mut [Piece]) {
    let mut prev: Option<usize> = None;
    for k in 0..pieces.len() {
        if !pieces[k].code {
            continue;
        }
        if let Some(a) = prev {
            let (x, y) = (&pieces[a], &pieces[k]);
            let need = x.text.contains('\n') || y.text.contains('\n') || (x.is_use && !y.is_use);
            if need && pieces[a + 1..=k].iter().all(|p| !p.blank) {
                pieces[a + 1].blank = true;
            }
        }
        prev = Some(k);
    }
}
