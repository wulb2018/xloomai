//! 会等待的函数（concurrency.md 第 3 节）和 lambda 里的等待点（X0442）；
//! `together` 的项经由调用修改线的字段（X0430，concurrency.md 7.3）；
//! `trial`、`hold`、`pay` 里换别的线（X0442，types.md 8.7）；
//! `trial` 块里可能改到哪些字段（`Typed::trial_fields`，grammar.md 6.3）。
//!
//! 类型检查之后做：函数体里直接有等待点（调用依赖的成员、`pay`、`together`、`wait`），
//! 或者调用了会等待的函数，这个函数就会等待。结果记在 `Typed::may_wait` 里，降级（W1.7）
//! 据此把会等待的函数编译成状态机。

use std::collections::{BTreeSet, HashMap, HashSet};

use x_syntax::ast::*;
use x_syntax::Diag;

use crate::load::{FileId, World};
use crate::ty::Ty;
use crate::typed::{key, Callee, FnKey, Key, Typed};
use crate::undo::{is_record, path_of, Touched, Write};

/// lambda 里的一处等待：直接的等待点，或者调用了某个函数（算完以后才知道它会不会等待）。
enum Site {
    /// 通过列表或映射里的位置调用可变方法，等待分析完成后再检查。
    Moving(FnKey, Pos, String),
    Wait(&'static str, &'static str),
    Call(FnKey, &'static str),
    /// `many` 依赖的循环变量用在了以后才执行的代码里（types.md 9.6）。
    Late(String),
}

/// 一个函数体：直接有没有等待点、有没有修改线的字段、有没有换别的线，调用了哪些函数。
#[derive(Default)]
struct Facts {
    direct: bool,
    writes: bool,
    replaces: bool,
    callees: Vec<FnKey>,
    /// 往前执行时直接改了线的哪些字段、调用了哪些函数：撤销的代码（`backward`、`undo`、补偿）里的不算。
    fields: BTreeSet<String>,
    /// 初值检查要计入读取、写入和撤销路径，不能直接用 fields。
    used: BTreeSet<String>,
    ahead: Vec<FnKey>,
}

/// 一个 `trial` 块：直接改了哪些字段，调用了哪些函数（lambda 里的也算，撤销的代码里的不算）。
struct TrialSite {
    block: Key,
    fields: BTreeSet<String>,
    callees: Vec<FnKey>,
}

/// `set` 的位置、方法的接收者（`a.b[i]`）说的是哪个字段。
fn field_of(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Name(n) => Some(n),
        ExprKind::Field { base, name } if matches!(base.kind, ExprKind::SelfRef) => Some(&name.name),
        ExprKind::Field { base, .. } | ExprKind::Index { base, .. } | ExprKind::Paren(base) => field_of(base),
        _ => None,
    }
}

/// [`analyze`] 的结果：会等待的函数、每个 `trial` 块可能改到的字段、线的每个成员改到的字段（undo.rs）、诊断。
type Found = (HashSet<FnKey>, HashMap<Key, Vec<String>>, HashMap<FnKey, Touched>, Vec<(FileId, Diag)>);

/// 遍历 `many` 依赖的循环，写进诊断里（[`Scan::held`]）。
const EACH: &str = "a loop over a many dependency";

struct Scan<'a> {
    typed: &'a Typed,
    file: FileId,
    /// 正在看的线（文件里的第几项）。线的成员互相调用时用它定位成员。
    strand: Option<usize>,
    receiver: Option<String>,
    /// 在几层 lambda 里面（`migrate` 的体也算一层）。
    lambda: usize,
    /// 报等待点时的称呼：`lambda` 或 `migrate`。
    ctx: &'static str,
    /// 在 lambda 里的 `do`、`pay` 里面：类型检查已经报过 X0442，这里不再重复。
    quiet: usize,
    /// 在几层 `together` 的项里面。
    together: usize,
    facts: Facts,
    sites: Vec<(Pos, Site)>,
    /// `together` 的项里调用的函数。
    together_calls: Vec<(Pos, FnKey)>,
    /// `together` 的项里的 `weave`（X0474）。
    together_weaves: Vec<Pos>,
    /// 在 `trial`、`hold` 块或者 `pay` 的调用里面：等待时不让出执行权，不能换别的线（types.md 8.7）。
    held: Option<&'static str>,
    /// 这些地方里换别的线（`None`）、调用函数（算完以后才知道它换不换）。
    held_sites: Vec<(Pos, &'static str, Option<FnKey>)>,
    /// 看过的 `trial` 块；`open` 是正在里面的几个（在 `trials` 里的第几个）。
    trials: Vec<TrialSite>,
    open: Vec<usize>,
    /// 在撤销的代码里面。
    back: bool,
    /// 在几层以后才执行的代码里面；正在遍历的 `many` 依赖：循环变量，循环写在第几层。
    later: usize,
    each: Vec<(String, usize)>,
    /// 改到的字段和调用的函数，撤销的代码里的也在内（undo.rs）；`places` 是改的地方的类型，和 `touched.writes` 一一对应。
    touched: Touched,
    places: Vec<Ty>,
    /// 改到的字段和局部的 `var`，撤销的代码里的也在内。
    names: BTreeSet<String>,
    in_place: BTreeSet<String>,
}

impl<'a> Scan<'a> {
    fn new(typed: &'a Typed, file: FileId, strand: Option<usize>) -> Self {
        Scan {
            typed,
            file,
            strand,
            receiver: None,
            lambda: 0,
            ctx: "a lambda",
            quiet: 0,
            together: 0,
            facts: Facts::default(),
            sites: Vec::new(),
            together_calls: Vec::new(),
            together_weaves: Vec::new(),
            held: None,
            held_sites: Vec::new(),
            trials: Vec::new(),
            open: Vec::new(),
            back: false,
            later: 0,
            each: Vec::new(),
            touched: Touched::default(),
            places: Vec::new(),
            names: BTreeSet::new(),
            in_place: BTreeSet::new(),
        }
    }

    fn wait(&mut self, pos: Pos, what: &'static str) {
        if self.lambda > 0 {
            if self.quiet == 0 {
                self.sites.push((pos, Site::Wait(what, self.ctx)));
            }
        } else {
            self.facts.direct = true;
        }
    }

    fn call(&mut self, pos: Pos, k: FnKey) {
        self.touched.calls.push((k, self.back));
        if !self.back {
            self.facts.ahead.push(k);
            for &t in &self.open {
                self.trials[t].callees.push(k);
            }
        }
        if self.lambda > 0 {
            if self.quiet == 0 {
                self.sites.push((pos, Site::Call(k, self.ctx)));
            }
        } else {
            self.facts.callees.push(k);
            if let Some(p) = self.held {
                self.held_sites.push((pos, p, Some(k)));
            }
            if self.together > 0 {
                self.together_calls.push((pos, k));
            }
        }
    }

    fn held(&mut self, place: &'static str, f: impl FnOnce(&mut Self)) {
        let saved = self.held.replace(place);
        f(self);
        self.held = saved;
    }

    fn items(&mut self, f: impl FnOnce(&mut Self)) {
        self.together += 1;
        f(self);
        self.together -= 1;
    }

    /// 以后才执行的代码（`undo`、`compensate`、`after quiet`、内层 `during`）：
    /// 不算这次执行的等待，但里面的 lambda 照样要查。
    fn deferred(&mut self, f: impl FnOnce(&mut Self)) {
        let saved = (std::mem::take(&mut self.facts), std::mem::replace(&mut self.back, true));
        self.later += 1;
        f(self);
        self.later -= 1;
        (self.facts, self.back) = saved;
    }

    fn quiet_in_lambda(&mut self, f: impl FnOnce(&mut Self)) {
        let q = self.lambda > 0;
        self.quiet += usize::from(q);
        f(self);
        self.quiet -= usize::from(q);
    }

    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Unpack { value, .. } => self.expr(value),
            StmtKind::Const(c) => {
                self.expr(&c.value);
                if let Some(e) = &c.else_ {
                    self.block(&e.body);
                }
            }
            StmtKind::Var { value, .. } | StmtKind::Provide { value, .. } => self.expr(value),
            StmtKind::Set { place, value } | StmtKind::RevAssign { place, value } => {
                let mut lhs = place;
                while let ExprKind::Paren(x) = &lhs.kind {
                    lhs = x;
                }
                self.scan_expr(place, matches!(lhs.kind, ExprKind::Name(_)));
                self.expr(value);
            }
            StmtKind::If { arms, else_ } => {
                for (c, b) in arms {
                    self.expr(c.value());
                    self.block(b);
                }
                if let Some(b) = else_ {
                    self.block(b);
                }
            }
            StmtKind::For(f) => {
                let (iter, body) = (&f.iter, &f.body);
                self.expr(iter);
                if let Some(step) = &f.step {
                    self.expr(step);
                }
                if self.typed.many.contains_key(&key(iter)) {
                    self.each.push((f.first.as_ref().map_or_else(String::new, |v| v.name.clone()), self.later));
                    self.held(EACH, |s| s.block(body));
                    self.each.pop();
                } else {
                    self.block(body);
                }
            }
            StmtKind::While { cond, body, .. } => {
                self.expr(cond.value());
                self.block(body);
            }
            StmtKind::Trial { body, otherwise } => {
                self.open.push(self.trials.len());
                self.trials.push(TrialSite { block: key(body), fields: BTreeSet::new(), callees: Vec::new() });
                self.held("a trial block", |s| s.block(body));
                self.open.pop();
                if let Some(b) = otherwise {
                    self.block(b);
                }
            }
            StmtKind::Hold(b) => self.held("a hold block", |s| s.block(b)),
            StmtKind::Draft(b) | StmtKind::Apply { body: b, .. } => self.block(b),
            StmtKind::During(d) => self.deferred(|s| s.block(&d.body)),
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            StmtKind::Require(e) | StmtKind::Expect(e) => self.expr(e),
            StmtKind::Wait(e) => {
                self.expr(e);
                self.wait(s.pos, "wait");
            }
            StmtKind::Fire { action, compensate, after_quiet, .. } => {
                if *after_quiet {
                    self.deferred(|s| s.expr(action));
                } else {
                    self.expr(action);
                }
                if let Some(c) = compensate {
                    self.deferred(|s| s.expr(c));
                }
            }
            StmtKind::Expr { expr, undo } => {
                self.expr(expr);
                if let Some(u) = undo {
                    self.deferred(|s| s.expr(u));
                }
            }
            StmtKind::Break(_) | StmtKind::Continue(_) => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        self.scan_expr(e, false);
    }

    fn scan_expr(&mut self, e: &Expr, replace: bool) {
        if let Some(crate::typed::Ref::Member(n)) = self.typed.refs.get(&key(e)) {
            self.facts.used.insert(n.clone());
        } else if let ExprKind::Field { base, name } = &e.kind {
            if matches!(self.typed.ty(&**base), Ty::Strand(_)) {
                self.facts.used.insert(name.name.clone());
            }
        }
        if self.typed.field_writes.contains(&key(e)) || self.typed.local_writes.contains(&key(e)) {
            self.names.extend(field_of(e).map(str::to_string));
            if !replace || self.typed.field_writes.contains(&key(e)) {
                self.in_place.extend(field_of(e).map(str::to_string));
            }
        }
        if self.typed.field_writes.contains(&key(e)) {
            self.facts.writes |= self.lambda == 0;
            self.facts.used.extend(field_of(e).map(str::to_owned));
            if let Some(path) = path_of(e) {
                self.touched.writes.push(Write { path, record: false, back: self.back });
                self.places.push(self.typed.ty(e));
            }
            if let Some(f) = field_of(e).filter(|_| !self.back) {
                self.facts.fields.insert(f.to_string());
                for &t in &self.open {
                    self.trials[t].fields.insert(f.to_string());
                }
            }
        }
        match &e.kind {
            ExprKind::Weave { .. } => {
                if self.together > 0 {
                    self.together_weaves.push(e.pos);
                }
                self.wait(e.pos, "weaving a strand");
            }
            ExprKind::Str(segs) => {
                for seg in segs {
                    if let StrSeg::Interp(x) = seg {
                        self.expr(x);
                    }
                }
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } | ExprKind::Field { base: x, .. } => self.expr(x),
            ExprKind::Do(x) => self.quiet_in_lambda(|s| s.expr(x)),
            ExprKind::List(xs) => xs.iter().for_each(|x| self.expr(x)),
            ExprKind::Record { fields, rest, .. } => {
                if let Some(old) = rest {
                    self.expr(old);
                }
                fields.iter().for_each(|(_, x)| self.expr(x));
            }
            ExprKind::Lambda { body, .. } => {
                self.lambda += 1;
                self.expr(body);
                self.lambda -= 1;
            }
            ExprKind::If { arms, else_ } => {
                for (c, x) in arms {
                    self.expr(c.value());
                    self.expr(x);
                }
                self.expr(else_);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for a in arms {
                    if let Some(g) = &a.guard {
                        self.expr(g);
                    }
                    match &a.body {
                        ArmBody::Expr(x) => self.expr(x),
                        ArmBody::Block(b) => self.block(b),
                    }
                }
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                args.iter().for_each(|a| self.expr(&a.value));
                match self.typed.calls.get(&key(e)) {
                    Some(Callee::Iface { .. }) => self.wait(e.pos, "calling a member of a dependency"),
                    Some(Callee::Tool { .. }) => self.wait(e.pos, "calling a tool"),
                    Some(Callee::Item { file, item, .. }) => {
                        let k = FnKey::Item { file: *file, item: *item };
                        self.call(e.pos, k);
                        let target = if let ExprKind::Index { base, .. } = &callee.kind { base.as_ref() } else { callee };
                        if let ExprKind::Field { base, name } = &target.kind {
                            let shared = self.typed.field_writes.contains(&key(&**base))
                                || (self.typed.local_writes.contains(&key(&**base)) && field_of(base) == self.receiver.as_deref());
                            if shared {
                                if let Some(path) = path_of(base).filter(|p| p.iter().any(|s| s == "[]")) {
                                    self.sites.push((base.pos, Site::Moving(k, name.pos, path.join(".").replace(".[]", "[…]"))));
                                }
                            }
                        }
                    }
                    Some(Callee::Member(m)) => {
                        if let Some(strand) = self.strand {
                            self.call(e.pos, FnKey::Member { file: self.file, strand, member: *m });
                        }
                    }
                    _ => {}
                }
            }
            ExprKind::Index { base, args } => {
                self.expr(base);
                args.iter().for_each(|x| self.expr(x));
            }
            ExprKind::Reweave(x) => self.expr(x),
            // lambda、`migrate` 里的 `reweave` 类型检查已经报过 X0442。
            ExprKind::Replace(_) | ExprKind::Plug(_) => {
                match &e.kind {
                    ExprKind::Replace(deps) => deps.iter().for_each(|(_, x)| self.expr(x)),
                    ExprKind::Plug(ops) => ops.iter().for_each(|(_, x)| self.expr(x)),
                    _ => {}
                }
                self.quiet_in_lambda(|s| s.wait(e.pos, "reweave"));
                if self.lambda == 0 {
                    self.facts.replaces = true;
                    if let Some(p) = self.held {
                        self.held_sites.push((e.pos, p, None));
                    }
                }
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
                self.expr(field);
                self.expr(old);
                if let Some(x) = within {
                    self.expr(x);
                }
                self.wait(e.pos, "wait");
            }
            // lambda 里的 `pay` 类型检查已经报过 X0442。
            ExprKind::Pay { call, within } => {
                self.quiet_in_lambda(|s| {
                    s.held("a pay call", |s| s.expr(call));
                    within.iter().for_each(|x| s.expr(x));
                    s.wait(e.pos, "pay");
                });
            }
            ExprKind::Fire { action, compensate } => {
                self.expr(action);
                if let Some(c) = compensate {
                    self.deferred(|s| s.expr(c));
                }
            }
            ExprKind::Together(items) => {
                self.items(|s| items.iter().for_each(|(_, x)| s.expr(x)));
                self.wait(e.pos, "together");
            }
            ExprKind::TogetherFor { iter, limit, body, .. } => {
                self.expr(iter);
                if let Some(l) = limit {
                    self.expr(l);
                }
                self.items(|s| s.expr(body));
                self.wait(e.pos, "together");
            }
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Qty { .. } | ExprKind::Char(_) | ExprKind::Bool(_) | ExprKind::Unit | ExprKind::SelfRef => {}
            ExprKind::Name(n) => {
                let of = self.each.iter().rev().find(|(v, _)| v == n);
                if of.is_some_and(|(_, at)| *at < self.later) && self.typed.many.contains_key(&key(e)) {
                    self.sites.push((e.pos, Site::Late(n.clone())));
                }
            }
        }
    }
}

/// 函数的名字，写进诊断里。
fn fn_name(w: &World, k: FnKey) -> String {
    let item = |f: FileId, i: usize| w.files[f].ast.as_ref().and_then(|a| a.items.get(i)).map(|it| &it.kind);
    match k {
        FnKey::Item { file, item: i } => match item(file, i) {
            Some(ItemKind::Fn(fd)) => fd.sig.name.name.clone(),
            Some(ItemKind::Act(a)) => a.sig.name.name.clone(),
            _ => "?".into(),
        },
        FnKey::Member { file, strand, member } => match item(file, strand) {
            Some(ItemKind::Strand(s)) => match s.members.get(member).map(|m| &m.kind) {
                Some(MemberKind::Fn(fd)) => fd.sig.name.name.clone(),
                Some(MemberKind::Act(a)) => a.sig.name.name.clone(),
                Some(MemberKind::Tool(t)) => t.name.name.clone(),
                _ => "?".into(),
            },
            _ => "?".into(),
        },
    }
}

/// 找出会等待的函数，并检查 lambda 里的等待点。`files` 是做过类型检查的文件。
/// 一个表达式（不算 lambda 里的、以后才执行的部分）执行时会不会等待：直接有等待点，或者调用了会等待的函数。
/// 要在算出 `Typed::may_wait` 之后调用。降级用它决定 `together` 的分支要不要编译成状态机。
pub fn expr_waits(typed: &Typed, file: FileId, strand: Option<usize>, e: &Expr) -> bool {
    let mut s = Scan::new(typed, file, strand);
    s.expr(e);
    s.facts.direct || s.facts.callees.iter().any(|k| typed.may_wait.contains(k))
}

/// 同 [`expr_waits`]，看一个块（例如 `act` 的 backward）。
pub fn block_waits(typed: &Typed, file: FileId, strand: Option<usize>, b: &Block) -> bool {
    let mut s = Scan::new(typed, file, strand);
    s.block(b);
    s.facts.direct || s.facts.callees.iter().any(|k| typed.may_wait.contains(k))
}

/// 执行一段代码时可能改到的东西。降级用它决定正在用的值要不要先留一份（types.md 7.1）。
#[derive(Debug, Default, Clone)]
pub struct Changes {
    /// 线的字段、局部的 `var` 的名字（X 不许重名，不用区分）。
    pub names: BTreeSet<String>,
    /// 在原位置改内容的根。不含整个换值的局部变量。
    pub in_place: BTreeSet<String>,
    /// 会等待：这期间别的调用可能改线的任何字段。
    pub waits: bool,
}

impl Changes {
    fn of(typed: &Typed, s: Scan) -> Changes {
        let mut c = Changes { waits: s.facts.direct, names: s.names, in_place: s.in_place };
        for (k, _) in &s.touched.calls {
            c.add_call(typed, *k);
        }
        c
    }

    /// 再加上调用 `k`。
    pub fn add_call(&mut self, typed: &Typed, k: FnKey) {
        self.names.extend(typed.changes.get(&k).into_iter().flatten().cloned());
        self.in_place.extend(typed.changes.get(&k).into_iter().flatten().cloned());
        self.waits |= typed.may_wait.contains(&k);
    }

    pub fn extend(&mut self, o: &Changes) {
        self.names.extend(o.names.iter().cloned());
        self.in_place.extend(o.in_place.iter().cloned());
        self.waits |= o.waits;
    }

    pub fn exprs<'e>(typed: &Typed, file: FileId, strand: Option<usize>, es: impl IntoIterator<Item = &'e Expr>) -> Changes {
        let mut s = Scan::new(typed, file, strand);
        es.into_iter().for_each(|e| s.expr(e));
        Changes::of(typed, s)
    }

    pub fn block(typed: &Typed, file: FileId, strand: Option<usize>, b: &Block) -> Changes {
        let mut s = Scan::new(typed, file, strand);
        s.block(b);
        Changes::of(typed, s)
    }
}

/// 线的每个成员可能改到的字段：自己改的，加上直接、间接调用的成员改的。
pub fn changes(touched: &HashMap<FnKey, Touched>) -> HashMap<FnKey, BTreeSet<String>> {
    transitive(touched, touched.iter().map(|(k, t)| (*k, t.writes.iter().filter_map(|w| w.path.first().cloned()).collect())).collect())
}

fn transitive(touched: &HashMap<FnKey, Touched>, mut out: HashMap<FnKey, BTreeSet<String>>) -> HashMap<FnKey, BTreeSet<String>> {
    loop {
        let mut grown = false;
        for (k, t) in touched {
            let more: Vec<String> = t.calls.iter().filter_map(|(c, _)| out.get(c)).flatten().filter(|n| !out[k].contains(*n)).cloned().collect();
            if !more.is_empty() {
                grown = true;
                out.get_mut(k).expect("just pushed").extend(more);
            }
        }
        if !grown {
            return out;
        }
    }
}

pub fn analyze(w: &World, typed: &Typed, files: &[FileId]) -> Found {
    let mut used = HashMap::new();
    let mut initializers = Vec::new();
    let mut touched: HashMap<FnKey, Touched> = HashMap::new();
    let mut facts: HashMap<FnKey, Facts> = HashMap::new();
    let mut sites: Vec<(FileId, Pos, Site)> = Vec::new();
    let mut together_calls: Vec<(FileId, Pos, FnKey)> = Vec::new();
    let mut together_weaves: Vec<(FileId, Pos)> = Vec::new();
    let mut held_sites: Vec<(FileId, Pos, &'static str, Option<FnKey>)> = Vec::new();
    let mut trials: Vec<TrialSite> = Vec::new();
    // `std.testing` 的 `call_raw`、`approve_raw`、`remove` 是测试用的宿主操作（xir.md 14.2），会等待。
    let testing = w.std_mods.get("testing").copied();
    let mut waiting_natives = Vec::new();
    let mut testing_remove = None;
    for &f in files {
        let Some(ast) = &w.files[f].ast else { continue };
        for (i, it) in ast.items.iter().enumerate() {
            let mut sc = Scan::new(typed, f, None);
            let mut own: Option<FnKey> = None;
            match &it.kind {
                ItemKind::Fn(fd) => {
                    own = Some(FnKey::Item { file: f, item: i });
                    if let Some(FnOwner::Receiver { mutable: true, name, .. }) = &fd.owner {
                        sc.receiver = Some(name.name.clone());
                    }
                    sc.block(&fd.body);
                    if fd.native && testing == Some(w.files[f].module) && fd.owner.is_none() {
                        match fd.sig.name.name.as_str() {
                            "call_raw" | "approve_raw" => waiting_natives.push(FnKey::Item { file: f, item: i }),
                            "remove" => {
                                waiting_natives.push(FnKey::Item { file: f, item: i });
                                testing_remove = Some(FnKey::Item { file: f, item: i });
                            }
                            _ => {}
                        }
                    }
                }
                ItemKind::Act(a) => {
                    own = Some(FnKey::Item { file: f, item: i });
                    sc.block(&a.forward);
                    sc.block(&a.backward);
                }
                ItemKind::Test(t) => sc.block(&t.body),
                ItemKind::Const(c) => sc.expr(&c.value),
                ItemKind::Record(r) => r.fields.iter().filter_map(|f| f.default.as_ref()).for_each(|v| sc.expr(v)),
                ItemKind::Strand(s) => {
                    let mut fields = Vec::new();
                    for (mi, m) in s.members.iter().enumerate() {
                        let mut ms = Scan::new(typed, f, Some(i));
                        let k = FnKey::Member { file: f, strand: i, member: mi };
                        let mine = match &m.kind {
                            MemberKind::Fn(fd) => {
                                ms.block(&fd.body);
                                true
                            }
                            MemberKind::Act(a) => {
                                ms.block(&a.forward);
                                ms.back = true;
                                ms.block(&a.backward);
                                ms.back = false;
                                true
                            }
                            MemberKind::Tool(t) => {
                                ms.block(&t.body);
                                true
                            }
                            MemberKind::Weave(b) => {
                                ms.block(b);
                                false
                            }
                            MemberKind::During(d) => {
                                ms.block(&d.body);
                                false
                            }
                            MemberKind::Var(v) => {
                                ms.expr(&v.init);
                                fields.push((k, &v.name.name, v.init.pos));
                                false
                            }
                            MemberKind::Keep(v) => {
                                ms.expr(&v.init);
                                fields.push((k, &v.name.name, v.init.pos));
                                false
                            }
                            MemberKind::Const(c) => {
                                ms.expr(&c.value);
                                false
                            }
                            MemberKind::Migrate(mg) => {
                                // 和 lambda 一样不能等待（types.md 9.5）。
                                ms.ctx = "migrate";
                                ms.lambda += 1;
                                ms.block(&mg.body);
                                ms.lambda -= 1;
                                ms.ctx = "a lambda";
                                false
                            }
                            MemberKind::Need(_) | MemberKind::Give(_) => false,
                        };
                        sites.extend(ms.sites.drain(..).map(|(p, s)| (f, p, s)));
                        together_calls.extend(ms.together_calls.drain(..).map(|(p, k)| (f, p, k)));
                        together_weaves.extend(ms.together_weaves.drain(..).map(|p| (f, p)));
                        held_sites.extend(ms.held_sites.drain(..).map(|(p, at, k)| (f, p, at, k)));
                        trials.append(&mut ms.trials);
                        for (wr, t) in ms.touched.writes.iter_mut().zip(&ms.places) {
                            wr.record = is_record(w, t);
                        }
                        used.insert(k, std::mem::take(&mut ms.facts.used));
                        touched.insert(k, std::mem::take(&mut ms.touched));
                        if mine {
                            facts.insert(k, ms.facts);
                        }
                    }
                    initializers.push((f, fields));
                }
                _ => {}
            }
            sites.extend(sc.sites.drain(..).map(|(p, s)| (f, p, s)));
            together_calls.extend(sc.together_calls.drain(..).map(|(p, k)| (f, p, k)));
            together_weaves.extend(sc.together_weaves.drain(..).map(|p| (f, p)));
            held_sites.extend(sc.held_sites.drain(..).map(|(p, at, k)| (f, p, at, k)));
            if let Some(k) = own {
                facts.insert(k, sc.facts);
            }
        }
    }
    for k in waiting_natives {
        facts.entry(k).or_default().direct = true;
    }

    let may = closure(&facts, |fx| fx.direct);
    let writes = closure(&facts, |fx| fx.writes);
    let replaces = closure(&facts, |fx| fx.replaces);

    let mut diags = Vec::new();
    // 初值按声明次序求值。局部同名的读取没有 Ref::Member，显式 self 则按接收者类型判断。
    let all = transitive(&touched, used);
    for (file, fields) in initializers {
        let order: HashMap<_, _> = fields.iter().enumerate().map(|(i, &(_, name, _))| (name, i)).collect();
        for (i, &(k, name, pos)) in fields.iter().enumerate() {
            for later in &all[&k] {
                if !order.get(later).is_some_and(|&j| j >= i) {
                    continue;
                }
                let via = touched[&k].calls.iter().find(|(f, _)| all.get(f).is_some_and(|s| s.contains(later)));
                let msg = if let Some(&(f, _)) = via {
                    format!("the initial value of `{name}` uses `{later}` through `{}`, and `{later}` has no value yet", fn_name(w, f))
                } else {
                    format!("the initial value of `{name}` uses `{later}`, which has no value yet")
                };
                let hint = if name == later { String::new() } else { format!("declare `{later}` before `{name}`, or ") };
                diags.push((file, Diag::new("X0332", pos.line, pos.col, msg).hint(format!("{hint}set `{name}` in `weave`"))));
            }
        }
    }
    for (f, pos, site) in sites {
        let msg = match site {
            Site::Moving(k, end, fallback) => {
                if may.contains(&k) {
                    let receiver = if pos.line == end.line {
                        w.files[f].src.lines().nth((pos.line - 1) as usize).unwrap_or_default().chars()
                            .skip((pos.col - 1) as usize).take((end.col - pos.col) as usize).collect::<String>()
                            .trim_end().trim_end_matches('.').trim_end().to_string()
                    } else {
                        fallback
                    };
                    diags.push((f, Diag::new("X0717", pos.line, pos.col,
                        format!("`{}` waits, and `{receiver}` may move while it waits", fn_name(w, k)))
                        .hint("wait first and change the item afterwards, or work on a copy in a `var`")));
                }
                continue;
            }
            Site::Wait(what, ctx) => (format!("{ctx} cannot wait ({what})"), ctx),
            Site::Call(k, ctx) if may.contains(&k) => (format!("{ctx} calls `{}`, a function that waits", fn_name(w, k)), ctx),
            Site::Call(..) => continue,
            Site::Late(n) => {
                diags.push((
                    f,
                    Diag::new("X0455", pos.line, pos.col, format!("`{n}` cannot be used in code that runs later (undo, compensate, after quiet)"))
                        .hint("by then the loop has finished and the strand may be gone: call it now, inside the loop, and keep the result (types.md 9.6)"),
                ));
                continue;
            }
        };
        let (msg, ctx) = msg;
        let hint = if ctx == "migrate" {
            "migrate runs while the strand is being replaced, so it cannot stop and wait (types.md 9.5)"
        } else {
            "a call through a function value never stops to wait (concurrency.md section 3): put this part in a fn and call it directly, or compute the value first and pass it into the lambda"
        };
        diags.push((f, Diag::new("X0442", pos.line, pos.col, msg).hint(hint)));
    }
    for (f, pos, place, k) in held_sites {
        let msg = match k {
            None => format!("{place} cannot replace other strands"),
            Some(k) if replaces.contains(&k) => format!("{place} cannot call `{}`, which replaces other strands", fn_name(w, k)),
            Some(_) => continue,
        };
        let hint = if place == EACH {
            "a strand in the loop can only be removed or replaced after the loop ends, so they would wait for each other forever (types.md 9.6): note what to replace in the loop, and replace it afterwards"
        } else {
            "while this waits it does not let others run, and the replacement waits for exactly that, so they would wait for each other forever (types.md 8.7): move it outside"
        };
        diags.push((f, Diag::new("X0442", pos.line, pos.col, msg).hint(hint)));
    }
    // 测试按顺序装配（xir.md 14.2）：together 的项里不能织入、拆出线。
    let x0474 = |pos: Pos, what: &str| {
        Diag::new("X0474", pos.line, pos.col, format!("the items of together run at the same time, so they cannot {what}"))
            .hint("a test sets things up in order: weave and remove outside, and only call tools and interfaces in together (testing.md 3.1)")
    };
    for (f, pos) in together_weaves {
        diags.push((f, x0474(pos, "weave a strand (weave)")));
    }
    for (f, pos, k) in &together_calls {
        if Some(*k) == testing_remove {
            diags.push((*f, x0474(*pos, "remove a strand (testing.remove)")));
        }
    }
    // 直接写在项里的修改类型检查已经报过；这里报经由调用的。
    for (f, pos, k) in together_calls {
        if writes.contains(&k) {
            diags.push((
                f,
                Diag::new("X0430", pos.line, pos.col, format!("the items of together run at the same time, so they cannot call `{}`, which changes fields of the strand", fn_name(w, k)))
                    .hint("let every item only return its result, and make the changes after together"),
            ));
        }
    }
    (may, trial_fields(&facts, trials), touched, diags)
}

/// 每个 `trial` 块里可能改到的字段：直接改的，加上里面调用的函数（直接或间接）改的。
fn trial_fields(facts: &HashMap<FnKey, Facts>, trials: Vec<TrialSite>) -> HashMap<Key, Vec<String>> {
    let mut out = HashMap::new();
    for t in trials {
        let mut fields = t.fields;
        let mut seen: HashSet<FnKey> = HashSet::new();
        let mut todo = t.callees;
        while let Some(k) = todo.pop() {
            if !seen.insert(k) {
                continue;
            }
            if let Some(fx) = facts.get(&k) {
                fields.extend(fx.fields.iter().cloned());
                todo.extend(&fx.ahead);
            }
        }
        if !fields.is_empty() {
            out.insert(t.block, fields.into_iter().collect());
        }
    }
    out
}

/// 不动点：本身满足 `own` 的函数，加上直接或间接调用了它们的函数。
fn closure(facts: &HashMap<FnKey, Facts>, own: impl Fn(&Facts) -> bool) -> HashSet<FnKey> {
    let mut set: HashSet<FnKey> = facts.iter().filter(|(_, fx)| own(fx)).map(|(k, _)| *k).collect();
    loop {
        let more: Vec<FnKey> = facts.iter().filter(|(k, fx)| !set.contains(k) && fx.callees.iter().any(|c| set.contains(c))).map(|(k, _)| *k).collect();
        if more.is_empty() {
            return set;
        }
        set.extend(more);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    const HEAD: &str = r#"/// i
interface W @1 {
    fn run() -> I64
}
/// m
membrane M @1 {
    from shared "Local\\x_waits"
    /// n
    field seq: U32 at 0x00 read
}
fn paid() -> Result[I64, String] uses pay {
    return ok(1)
}
/// s
strand Main @1 {
    need w: W@1 optional
    need v: W@1 optional
    need must: W@1
    need m: M@1 optional
    fn swap(p: String) uses reweave {
        const r = reweave {
            replace w with p
        }
        log("\{r}")
    }
    fn me(p: String) uses reweave {
        const r = reweave {
            replace self with p
        }
        log("\{r}")
    }
"#;

    /// `body` 是线的其余成员。返回诊断的代码和行号，行号从 `body` 的第一行算起。
    fn check(body: &str) -> Vec<(String, u32)> {
        let path = crate::abs_path(&std::env::temp_dir().join("x-waits-test.x"));
        let src = format!("{HEAD}{body}\n}}\n");
        let prog = crate::load_program_overlay(&[path.to_str().expect("路径是 UTF-8")], HashMap::from([(path.clone(), src)])).expect("能装入");
        let skip = HEAD.lines().count() as i64;
        prog.report.diags.iter().map(|d| (d.diag.code.to_string(), (i64::from(d.diag.line) - skip) as u32)).collect()
    }

    fn one(body: &str, code: &str, line: u32) {
        assert_eq!(check(body), [(code.to_string(), line)], "{body}");
    }

    #[test]
    fn initializers_use_only_earlier_fields() {
        for body in [
            "    var a: I64 = b\n    keep b: I64 = 1",
            "    var a: I64 = a",
            "    keep a: I64 = calc()\n    var b: I64 = 1\n    fn calc() -> I64 {\n        return fetch()\n    }\n    fn fetch() -> I64 {\n        return b\n    }",
            "    var a: I64 = calc()\n    var b: I64 = 1\n    fn calc() -> I64 {\n        set b = 2\n        return 1\n    }",
        ] {
            one(body, "X0332", 1);
        }
        assert_eq!(check("    var b: I64 = 1\n    var a: I64 = b"), []);
        // 线内同名由名字检查单独报 X0173，不能把参数误认为未初始化字段。
        one("    var a: I64 = calc(b: 2)\n    var b: I64 = 1\n    fn calc(b: I64) -> I64 {\n        return b\n    }", "X0173", 3);
        one(r#"    var a: I64 = calc()
    var b: I64 = 1
    fn calc() -> I64 {
        return do change()
    }
    act change() -> I64 {
        forward {
            return 1
        }
        backward(old) {
            set b = old
        }
    }"#, "X0332", 1);
    }

    /// 能写的地方：工具、函数、循环；`during` 外面用可选依赖的键不报 X0451。
    #[test]
    fn replace_others_ok() {
        for body in [
            "    fn a(p: String) -> Bool uses reweave {\n        const r = reweave {\n            replace w with p\n            replace v with \"\\{p}2\"\n        }\n        return match r {\n            ok(_) => true\n            err(_) => false\n        }\n    }",
            // 换自己不等待，可以写在 hold、trial 里。
            "    fn a() uses reweave {\n        hold {\n            me(\"p\")\n        }\n        trial {\n            me(\"p\")\n        }\n    }",
        ] {
            assert_eq!(check(body), [], "{body}");
        }
    }

    /// 键要是可选的接口依赖（types.md 8.7）。
    #[test]
    fn replace_keys() {
        let f = |line: &str| format!("    fn a() uses reweave {{\n        const r = reweave {{\n            {line}\n        }}\n        log(\"\\{{r}}\")\n    }}");
        one(&f("replace must with \"p\""), "X0444", 3);
        one(&f("replace m with \"p\""), "X0444", 3);
        one(&f("replace nope with \"p\""), "X0170", 3);
        one(&f("replace w with 1"), "X0320", 3);
        one(&f("replace w with \"p\"\n            replace w with \"q\""), "X0032", 4);
        one(&f("replace w with \"p\"\n            retire \"a.B\""), "X0032", 4);
        one(&f("retire \"a.B\"\n            replace w with \"p\""), "X0032", 4);
        one(&f("replace self with \"p\"\n            insert \"q\""), "X0032", 4);
        one(&f("replace w with \"p\"\n            replace self with \"q\""), "X0032", 4);
    }

    /// 装拆插件（types.md 8.8）：两种能混着写，后面是 `String`；能写在哪里和换别的线一样。
    #[test]
    fn plug() {
        let f = |line: &str| format!("    fn a(p: String) uses reweave {{\n        const r = reweave {{\n            {line}\n        }}\n        log(\"\\{{r}}\")\n    }}");
        for ok in ["insert p", "retire p", "insert \"\\{p}.xs\"\n            retire \"a.B\"\n            insert p"] {
            assert_eq!(check(&f(ok)), [], "{ok}");
        }
        one(&f("insert 1"), "X0320", 3);
        one(&f("retire v"), "X0320", 3);
        one(&f("retire nope"), "X0170", 3);
        one("    fn a() uses reweave {\n        const r = reweave {}\n        log(\"\\{r}\")\n    }", "X0020", 2);
        one("    fn a() uses reweave {\n        reweave {\n            insert \"p\"\n        }\n    }", "X0353", 2);
        one("    fn a() {\n        const r = reweave {\n            insert \"p\"\n        }\n        log(\"\\{r}\")\n    }", "X0441", 2);
        let held = "    fn b() uses reweave {\n        const r = reweave {\n            insert \"p\"\n        }\n        log(\"\\{r}\")\n    }\n    fn a() uses reweave {\n        hold {\n            b()\n        }\n    }";
        one(held, "X0442", 9);
        one(&held.replace("hold {", "trial {"), "X0442", 9);
    }

    /// 等待时不让出执行权的地方不能换别的线，隔着函数也不行（types.md 8.7）。
    #[test]
    fn replace_where_held() {
        one("    fn a() uses reweave {\n        hold {\n            swap(\"p\")\n        }\n    }", "X0442", 3);
        one("    fn a() uses reweave {\n        trial {\n            swap(\"p\")\n        }\n    }", "X0442", 3);
        one("    fn a() uses reweave {\n        trial {\n            const r = reweave {\n                replace w with \"p\"\n            }\n            log(\"\\{r}\")\n        }\n    }", "X0442", 3);
        one("    fn b() uses reweave {\n        swap(\"p\")\n    }\n    fn a() uses reweave {\n        hold {\n            b()\n        }\n    }", "X0442", 6);
        one("    during w {\n        const r = reweave {\n            replace v with \"p\"\n        }\n        log(\"\\{r}\")\n    }", "X0442", 2);
        one("    fn a() {\n        const r = reweave {\n            replace w with \"p\"\n        }\n        log(\"\\{r}\")\n    }", "X0441", 2);
    }

    const MANY: &str = r#"/// f
interface F @1 {
    fn name() -> String
    act mark()
}
/// m
membrane M @1 {
    from shared "Local\\x_many"
    /// n
    field seq: U32 at 0x00 read
}
/// s
strand Main @1 {
    need fs: F@1 many
    fn touch() {
        log("t")
    }
    fn swap(p: String) uses reweave {
        const r = reweave {
            insert p
        }
        log("\{r}")
    }
"#;

    fn many(body: &str) -> Vec<(String, u32)> {
        let path = crate::abs_path(&std::env::temp_dir().join("x-many-test.x"));
        let src = format!("{MANY}{body}\n}}\n");
        let prog = crate::load_program_overlay(&[path.to_str().expect("路径是 UTF-8")], HashMap::from([(path.clone(), src)])).expect("能装入");
        let skip = MANY.lines().count() as i64;
        prog.report.diags.iter().map(|d| (d.diag.code.to_string(), (i64::from(d.diag.line) - skip) as u32)).collect()
    }

    /// `many` 的依赖（types.md 9.6）：能写的地方。
    #[test]
    fn many_ok() {
        for body in [
            "    fn a() -> List[String] {\n        var out: List[String] = []\n        for f in fs {\n            out.push(f.name())\n            for g in fs {\n                out.push(g.name())\n            }\n        }\n        return out\n    }",
            "    fn a() {\n        for f in fs {\n            const r = together {\n                x: f.name()\n                y: f.name()\n            }\n            log(r.x)\n            log(r.y)\n        }\n    }",
            // 循环以外再换；循环里换自己不等待。
            "    fn a() uses reweave {\n        for f in fs {\n            log(f.name())\n            const r = reweave {\n                replace self with \"p\"\n            }\n            log(\"\\{r}\")\n        }\n        swap(\"p\")\n    }",
            "    /// g\n    give g: F@1 many\n    fn name() -> String {\n        return \"\"\n    }\n    act mark() {\n        forward {\n        }\n        backward {\n        }\n    }\n    weave {\n        provide g = self\n    }",
        ] {
            assert_eq!(many(body), [], "{body}");
        }
    }

    #[test]
    fn many_misused() {
        let one = |body: &str, code: &str, line: u32| assert_eq!(many(body), [(code.to_string(), line)], "{body}");
        let within = |s: &str| format!("    fn a() uses reweave {{\n        for f in fs {{\n            {s}\n        }}\n    }}");
        // 名字只能写在 for 里，循环变量只能当场调用。
        one("    fn a() {\n        log(fs.name())\n    }", "X0455", 2);
        one("    fn a() {\n        log(\"\\{fs}\")\n    }", "X0455", 2);
        one("    fn a() -> List[String] {\n        return together for f in fs {\n            f.name()\n        }\n    }", "X0455", 2);
        one(&within("const g = f\n            log(g.name())"), "X0453", 3);
        one(&within("log(\"\\{f}\")"), "X0322", 3);
        one(&within("do f.mark()"), "X0455", 3);
        one(&within("do touch() undo log(f.name())"), "X0455", 3);
        // 名单里的线要等循环做完才能拆、才能换。
        one(&within("log(f.name())\n            swap(\"p\")"), "X0442", 4);
        // 声明。
        one("    need m: M@1 many", "X0455", 1);
        one("    need g: F@1 optional many", "X0455", 1);
        one("    need g: F@1 many optional", "X0455", 1);
        one("    during fs {\n        log(\"1\")\n    }", "X0455", 1);
        one("    fn a() uses reweave {\n        const r = reweave {\n            replace fs with \"p\"\n        }\n        log(\"\\{r}\")\n    }", "X0444", 3);
    }
}
