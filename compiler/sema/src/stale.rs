//! 跨等待的"先读后写"（X0460，警告；concurrency.md 第 6 节）。
//!
//! 写线的字段时，用到的值如果是在等待点之前从同一个字段读出的，等待期间别的调用可能已经改过这个字段，
//! 用旧值算出来的结果会冲掉别人的修改。
//!
//! 做法：按执行顺序走一遍线的每个函数体，记下每个值（局部名字、正在算的表达式）的来历：
//! 从哪个字段读出、读之后有没有经过等待点。分支的结果取并集，循环体走两遍。
//! 读、等、写整个在同一个 `hold` 或 `trial` 块里时不算。这是警告：宁可漏报，不要误报。

use std::collections::{HashMap, HashSet};

use x_syntax::ast::*;
use x_syntax::Diag;

use crate::load::{FileId, World};
use crate::typed::{key, Callee, FnKey, Ref, Typed};

/// 一个值的来历：它（直接或经由局部名字）是从线的哪个字段读出来的。
#[derive(Debug, Clone, PartialEq)]
struct Taint {
    /// 读的位置：字段名加后面的 `.字段`，下标写成 `[]`。
    place: Vec<String>,
    /// 经由的局部名字；直接读的是 `None`。
    via: Option<String>,
    /// 读的时候所在的 `hold` / `trial` 块，外层在前。
    blocks: Vec<u32>,
    /// 读之后经过了等待点，并且不在同一个 `hold` / `trial` 块里。
    stale: bool,
    /// 读之后经过的等待点都在这个块里：离开这个块就算 `stale`。
    guard: Option<u32>,
}

type Locals = HashMap<String, Vec<Taint>>;

fn union_into(dst: &mut Vec<Taint>, src: &[Taint]) {
    for t in src {
        if !dst.contains(t) {
            dst.push(t.clone());
        }
    }
}

fn merge(states: Vec<Locals>) -> Locals {
    let mut out = Locals::new();
    for st in states {
        for (n, ts) in st {
            union_into(out.entry(n).or_default(), &ts);
        }
    }
    out
}

/// 两个位置有没有重叠：一个包含另一个。
fn overlaps(a: &[String], b: &[String]) -> bool {
    a.iter().zip(b).all(|(x, y)| x == y)
}

fn place_text(p: &[String]) -> String {
    let mut s = String::new();
    for seg in p {
        if seg == "[]" {
            s.push_str("[…]");
        } else {
            if !s.is_empty() {
                s.push('.');
            }
            s.push_str(seg);
        }
    }
    s
}

struct Flow<'a> {
    typed: &'a Typed,
    file: FileId,
    strand: usize,
    /// 线的 `var`、`keep` 的名字。
    fields: &'a HashSet<String>,
    locals: Locals,
    /// 正在算的表达式里已经得到的值的来历。
    temps: Vec<Taint>,
    /// 当前所在的 `hold` / `trial` 块。
    blocks: Vec<u32>,
    next_block: u32,
    /// 写在织入体、`during` 体里的 `during`：各自另算。
    nested: Vec<&'a Block>,
    out: Vec<Diag>,
    seen: HashSet<(u32, u32)>,
}

impl<'a> Flow<'a> {
    fn new(typed: &'a Typed, file: FileId, strand: usize, fields: &'a HashSet<String>) -> Self {
        Flow {
            typed,
            file,
            strand,
            fields,
            locals: Locals::new(),
            temps: Vec::new(),
            blocks: Vec::new(),
            next_block: 0,
            nested: Vec::new(),
            out: Vec::new(),
            seen: HashSet::new(),
        }
    }

    // ------------------------------------------------------------ 等待点与块

    fn wait(&mut self) {
        let now = self.blocks.clone();
        let depth = |b: u32| now.iter().position(|&x| x == b).unwrap_or(0);
        let mark = |t: &mut Taint| {
            if t.stale {
                return;
            }
            // 读和这个等待点都在里面的块，取最外层的：写只要还在它里面，这次等待就不算。
            match t.blocks.iter().copied().find(|b| now.contains(b)) {
                None => {
                    t.stale = true;
                    t.guard = None;
                }
                Some(b) => {
                    // 几次等待各自要求写在某个块里，要同时满足就取其中最内层的。
                    t.guard = Some(match t.guard {
                        Some(g) if depth(g) > depth(b) => g,
                        _ => b,
                    });
                }
            }
        };
        self.locals.values_mut().flatten().for_each(mark);
        self.temps.iter_mut().for_each(mark);
    }

    fn guarded(&mut self, f: impl FnOnce(&mut Self)) {
        let b = self.next_block;
        self.next_block += 1;
        self.blocks.push(b);
        f(self);
        self.blocks.pop();
        let leave = |t: &mut Taint| {
            if t.guard == Some(b) {
                t.stale = true;
                t.guard = None;
            }
        };
        self.locals.values_mut().flatten().for_each(leave);
        self.temps.iter_mut().for_each(leave);
    }

    /// 算一个表达式，返回它的值的来历。
    fn value(&mut self, e: &'a Expr) -> Vec<Taint> {
        let m = self.temps.len();
        self.expr(e);
        self.temps.split_off(m)
    }

    fn write(&mut self, wp: &[String], ts: &[Taint], pos: Pos) {
        let Some(t) = ts.iter().find(|t| t.stale && overlaps(&t.place, wp)) else { return };
        if !self.seen.insert((pos.line, pos.col)) {
            return;
        }
        let (what, from) = (place_text(wp), place_text(&t.place));
        let msg = match &t.via {
            Some(v) => format!("`{v}`, used to write `{what}`, was read from `{from}` before waiting"),
            None => format!("`{from}`, used to write `{what}`, was read before waiting"),
        };
        self.out.push(
            Diag::new("X0460", pos.line, pos.col, msg)
                .hint("other calls may have changed it during the wait, and a result computed from the old value would overwrite their changes: read it again after waiting, or put the read, the wait and the write in `hold { }`"),
        );
    }

    // ------------------------------------------------------------ 位置

    /// 线的字段（或者它的一部分）的位置；不是字段时为 `None`。
    fn field_place(&self, e: &Expr) -> Option<Vec<String>> {
        match &e.kind {
            ExprKind::Name(n) => {
                let is_field = matches!(self.typed.refs.get(&key(e)), Some(Ref::Member(m)) if m == n) && self.fields.contains(n);
                is_field.then(|| vec![n.clone()])
            }
            ExprKind::Field { base, name } if matches!(base.kind, ExprKind::SelfRef) => {
                self.fields.contains(&name.name).then(|| vec![name.name.clone()])
            }
            ExprKind::Field { base, name } => {
                let mut p = self.field_place(base)?;
                p.push(name.name.clone());
                Some(p)
            }
            ExprKind::Index { base, .. } => {
                let mut p = self.field_place(base)?;
                p.push("[]".into());
                Some(p)
            }
            ExprKind::Paren(x) => self.field_place(x),
            _ => None,
        }
    }

    /// 局部名字（或者它的一部分）的名字。
    fn local_root(&self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Name(n) if !self.typed.refs.contains_key(&key(e)) => Some(n.clone()),
            ExprKind::Field { base, .. } | ExprKind::Index { base, .. } | ExprKind::Paren(base) => self.local_root(base),
            _ => None,
        }
    }

    /// 下标里的表达式也要算（它们可能等待）。
    fn index_args(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Field { base, .. } | ExprKind::Paren(base) => self.index_args(base),
            ExprKind::Index { base, args } => {
                self.index_args(base);
                args.iter().for_each(|x| self.expr(x));
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ 表达式

    fn expr(&mut self, e: &'a Expr) {
        if let Some(p) = self.field_place(e) {
            self.index_args(e);
            self.temps.push(Taint { place: p, via: None, blocks: self.blocks.clone(), stale: false, guard: None });
            return;
        }
        match &e.kind {
            ExprKind::Weave { .. } => {}
            ExprKind::Name(n) => {
                if !self.typed.refs.contains_key(&key(e)) {
                    if let Some(ts) = self.locals.get(n) {
                        let ts: Vec<Taint> = ts.iter().map(|t| Taint { via: Some(n.clone()), ..t.clone() }).collect();
                        self.temps.extend(ts);
                    }
                }
            }
            ExprKind::Str(segs) => {
                for seg in segs {
                    if let StrSeg::Interp(x) = seg {
                        self.expr(x);
                    }
                }
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } | ExprKind::Field { base: x, .. } | ExprKind::Do(x) => self.expr(x),
            ExprKind::List(xs) => xs.iter().for_each(|x| self.expr(x)),
            ExprKind::Record { fields, rest, .. } => {
                if let Some(old) = rest {
                    self.expr(old);
                }
                fields.iter().for_each(|(_, x)| self.expr(x));
            }
            // lambda 里不能等待（X0442），里面读的字段也不跟踪。
            ExprKind::Lambda { .. } => {}
            ExprKind::If { arms, else_ } => {
                let mut states = Vec::new();
                for (c, x) in arms {
                    self.condition(c);
                    states.push(self.branch(|f| f.expr(x)));
                }
                states.push(self.branch(|f| f.expr(else_)));
                self.locals = merge(states);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                let mut base = self.locals.clone();
                let mut states = Vec::new();
                for a in arms {
                    self.locals = base.clone();
                    if let Some(g) = &a.guard {
                        self.expr(g);
                        // 条件不成立，接着看后面的分支。
                        base = merge(vec![base, self.locals.clone()]);
                    }
                    match &a.body {
                        ArmBody::Expr(x) => self.expr(x),
                        ArmBody::Block(b) => self.block(b),
                    }
                    states.push(std::mem::take(&mut self.locals));
                }
                self.locals = if states.is_empty() { base } else { merge(states) };
            }
            ExprKind::Call { callee, args } => self.call(e, callee, args),
            ExprKind::Index { base, args } => {
                self.expr(base);
                args.iter().for_each(|x| self.expr(x));
            }
            ExprKind::Reweave(x) => self.expr(x),
            ExprKind::Replace(deps) => {
                let m = self.temps.len();
                deps.iter().for_each(|(_, x)| self.expr(x));
                self.wait();
                // 值是宿主的回答，和路径无关。
                self.temps.truncate(m);
            }
            ExprKind::Plug(ops) => {
                let m = self.temps.len();
                ops.iter().for_each(|(_, x)| self.expr(x));
                self.wait();
                self.temps.truncate(m);
            }
            ExprKind::Try { inner, context } => {
                self.expr(inner);
                if let Some(c) = context {
                    self.expr(c);
                }
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::WaitField { field, old, within } => {
                let m = self.temps.len();
                self.expr(field);
                self.expr(old);
                if let Some(x) = within {
                    self.expr(x);
                }
                self.wait();
                // 值是等到以后从膜里新读的，和旧值、时限无关。
                self.temps.truncate(m);
            }
            ExprKind::Pay { call, within } => {
                within.iter().for_each(|x| self.expr(x));
                self.expr(call);
                self.wait();
            }
            // `compensate` 以后才执行，不算这里。
            ExprKind::Fire { action, .. } => self.expr(action),
            ExprKind::Together(items) => {
                items.iter().for_each(|(_, x)| self.expr(x));
                self.wait();
            }
            ExprKind::TogetherFor { iter, limit, body, .. } => {
                self.expr(iter);
                if let Some(l) = limit {
                    self.expr(l);
                }
                self.expr(body);
                self.wait();
            }
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Qty { .. } | ExprKind::Char(_) | ExprKind::Bool(_) | ExprKind::Unit | ExprKind::SelfRef => {}
        }
    }

    fn call(&mut self, e: &'a Expr, callee: &'a Expr, args: &'a [Arg]) {
        // 对字段调用会修改接收者的方法（例如 `items.push(x)`）：这是一次写，用到的值是参数。
        let recv = match &callee.kind {
            ExprKind::Field { base, .. } => Some(&**base),
            _ => None,
        };
        let write = recv.filter(|r| self.typed.field_writes.contains(&key(*r))).and_then(|r| self.field_place(r).map(|p| (p, r.pos)));
        if let Some(r) = recv {
            self.expr(r);
        }
        let m = self.temps.len();
        args.iter().for_each(|a| self.expr(&a.value));
        let waits = match self.typed.calls.get(&key(e)) {
            Some(Callee::Iface { .. }) => true,
            Some(Callee::Item { file, item, .. }) => self.typed.may_wait.contains(&FnKey::Item { file: *file, item: *item }),
            Some(Callee::Member(i)) => self.typed.may_wait.contains(&FnKey::Member { file: self.file, strand: self.strand, member: *i }),
            _ => false,
        };
        if waits {
            self.wait();
        }
        if let Some((wp, pos)) = write {
            let ts = self.temps[m..].to_vec();
            self.write(&wp, &ts, pos);
        }
    }

    // ------------------------------------------------------------ 语句

    fn block(&mut self, b: &'a Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
    }

    /// 一个分支：从现在的状态出发走一遍，返回走完的状态，现在的状态不变。
    fn branch(&mut self, f: impl FnOnce(&mut Self)) -> Locals {
        let saved = self.locals.clone();
        f(self);
        std::mem::replace(&mut self.locals, saved)
    }

    /// 循环：执行零次、一次、两次的状态取并集（第二次能看到第一次留下的值）。
    fn looping(&mut self, mut f: impl FnMut(&mut Self)) {
        let zero = self.locals.clone();
        f(self);
        f(self);
        let after = std::mem::take(&mut self.locals);
        self.locals = merge(vec![zero, after]);
    }

    fn condition(&mut self, c: &'a Cond) {
        match c {
            Cond::Expr(e) => self.expr(e),
            Cond::Bind { name, value } => {
                let ts = self.value(value);
                self.locals.insert(name.name.clone(), ts);
            }
        }
    }

    fn stmt(&mut self, s: &'a Stmt) {
        let m = self.temps.len();
        match &s.kind {
            StmtKind::Unpack { pat, value } => {
                let ts = self.value(value);
                let mut todo = vec![pat];
                while let Some(p) = todo.pop() {
                    if let Pattern::Name { path, .. } = p {
                        self.locals.insert(path[0].name.clone(), ts.clone());
                    }
                    todo.extend(p.parts());
                }
            }
            StmtKind::Const(c) => {
                let ts = self.value(&c.value);
                if let Some(e) = &c.else_ {
                    self.branch(|f| f.block(&e.body));
                }
                self.locals.insert(c.name.name.clone(), ts);
            }
            StmtKind::Var { name, value, .. } => {
                let ts = self.value(value);
                self.locals.insert(name.name.clone(), ts);
            }
            StmtKind::Set { place, value } => {
                self.index_args(place);
                let ts = self.value(value);
                if self.typed.field_writes.contains(&key(place)) {
                    if let Some(wp) = self.field_place(place) {
                        self.write(&wp, &ts, place.pos);
                    }
                } else if let Some(n) = self.local_root(place) {
                    if matches!(place.kind, ExprKind::Name(_)) {
                        self.locals.insert(n, ts);
                    } else {
                        union_into(self.locals.entry(n).or_default(), &ts);
                    }
                }
            }
            StmtKind::RevAssign { value, .. } => self.expr(value),
            StmtKind::If { arms, else_ } => {
                let mut states = Vec::new();
                for (c, b) in arms {
                    self.condition(c);
                    states.push(self.branch(|f| f.block(b)));
                }
                match else_ {
                    Some(b) => states.push(self.branch(|f| f.block(b))),
                    None => states.push(self.locals.clone()),
                }
                self.locals = merge(states);
            }
            StmtKind::For(loop_) => {
                let mut ts = self.value(&loop_.iter);
                if let Some(step) = &loop_.step {
                    let step_ts = self.value(step);
                    ts.extend(step_ts);
                }
                for var in loop_.names() {
                    self.locals.insert(var.name.clone(), ts.clone());
                }
                self.looping(|f| f.block(&loop_.body));
            }
            StmtKind::While { cond, body, .. } => {
                self.condition(cond);
                self.looping(|f| {
                    f.block(body);
                    f.condition(cond);
                });
            }
            StmtKind::Trial { body, otherwise } => {
                self.guarded(|f| f.block(body));
                if let Some(o) = otherwise {
                    let done = self.locals.clone();
                    self.block(o);
                    let failed = std::mem::take(&mut self.locals);
                    self.locals = merge(vec![done, failed]);
                }
            }
            StmtKind::Hold(b) => self.guarded(|f| f.block(b)),
            StmtKind::Draft(b) | StmtKind::Apply { body: b, .. } => self.block(b),
            StmtKind::During(d) => self.nested.push(&d.body),
            StmtKind::Return(Some(e)) | StmtKind::Require(e) | StmtKind::Expect(e) | StmtKind::Provide { value: e, .. } => self.expr(e),
            StmtKind::Wait(e) => {
                self.expr(e);
                self.wait();
            }
            // `compensate`、`undo`、`after quiet` 以后才执行，不算这里。
            StmtKind::Fire { action, after_quiet, .. } => {
                if !*after_quiet {
                    self.expr(action);
                }
            }
            StmtKind::Expr { expr, .. } => self.expr(expr),
            StmtKind::Return(None) | StmtKind::Break(_) | StmtKind::Continue(_) => {}
        }
        self.temps.truncate(m);
    }
}

/// 检查做过类型检查的文件里每根线的函数体。要在算出 `Typed::may_wait` 之后调用。
pub fn analyze(w: &World, typed: &Typed, files: &[FileId]) -> Vec<(FileId, Diag)> {
    let mut out = Vec::new();
    for &f in files {
        let Some(ast) = &w.files[f].ast else { continue };
        for (i, it) in ast.items.iter().enumerate() {
            let ItemKind::Strand(s) = &it.kind else { continue };
            let fields: HashSet<String> = s
                .members
                .iter()
                .filter_map(|m| match &m.kind {
                    MemberKind::Var(v) => Some(v.name.name.clone()),
                    MemberKind::Keep(k) => Some(k.name.name.clone()),
                    _ => None,
                })
                .collect();
            let mut bodies: Vec<&Block> = Vec::new();
            for m in &s.members {
                match &m.kind {
                    MemberKind::Fn(fd) => bodies.push(&fd.body),
                    MemberKind::Act(a) => {
                        bodies.push(&a.forward);
                        bodies.push(&a.backward);
                    }
                    MemberKind::Tool(t) => bodies.push(&t.body),
                    MemberKind::Weave(b) => bodies.push(b),
                    MemberKind::During(d) => bodies.push(&d.body),
                    _ => {}
                }
            }
            while let Some(b) = bodies.pop() {
                let mut fl = Flow::new(typed, f, i, &fields);
                fl.block(b);
                bodies.append(&mut fl.nested);
                out.extend(fl.out.into_iter().map(|d| (f, d)));
            }
        }
    }
    out
}
