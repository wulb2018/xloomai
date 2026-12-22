//! 会等待的函数（concurrency.md 第 3 节）和 lambda 里的等待点（X0442）；
//! `together` 的项经由调用修改线的字段（X0430，concurrency.md 7.3）。
//!
//! 类型检查之后做：函数体里直接有等待点（调用依赖的成员、`pay`、`together`、`wait`），
//! 或者调用了会等待的函数，这个函数就会等待。结果记在 `Typed::may_wait` 里，降级（W1.7）
//! 据此把会等待的函数编译成状态机。

use std::collections::{HashMap, HashSet};

use x_syntax::ast::*;
use x_syntax::Diag;

use crate::load::{FileId, World};
use crate::typed::{key, Callee, FnKey, Typed};

/// lambda 里的一处等待：直接的等待点，或者调用了某个函数（算完以后才知道它会不会等待）。
enum Site {
    Wait(&'static str, &'static str),
    Call(FnKey, &'static str),
}

/// 一个函数体：直接有没有等待点、有没有修改线的字段，调用了哪些函数。
#[derive(Default)]
struct Facts {
    direct: bool,
    writes: bool,
    callees: Vec<FnKey>,
}

struct Scan<'a> {
    typed: &'a Typed,
    file: FileId,
    /// 正在看的线（文件里的第几项）。线的成员互相调用时用它定位成员。
    strand: Option<usize>,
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
}

impl<'a> Scan<'a> {
    fn new(typed: &'a Typed, file: FileId, strand: Option<usize>) -> Self {
        Scan {
            typed,
            file,
            strand,
            lambda: 0,
            ctx: "lambda",
            quiet: 0,
            together: 0,
            facts: Facts::default(),
            sites: Vec::new(),
            together_calls: Vec::new(),
            together_weaves: Vec::new(),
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
        if self.lambda > 0 {
            if self.quiet == 0 {
                self.sites.push((pos, Site::Call(k, self.ctx)));
            }
        } else {
            self.facts.callees.push(k);
            if self.together > 0 {
                self.together_calls.push((pos, k));
            }
        }
    }

    fn items(&mut self, f: impl FnOnce(&mut Self)) {
        self.together += 1;
        f(self);
        self.together -= 1;
    }

    /// 以后才执行的代码（`undo`、`compensate`、`after quiet`、内层 `during`）：
    /// 不算这次执行的等待，但里面的 lambda 照样要查。
    fn deferred(&mut self, f: impl FnOnce(&mut Self)) {
        let saved = std::mem::take(&mut self.facts);
        f(self);
        self.facts = saved;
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
            StmtKind::Const(c) => {
                self.expr(&c.value);
                if let Some(e) = &c.else_ {
                    self.block(&e.body);
                }
            }
            StmtKind::Var { value, .. } | StmtKind::Provide { value, .. } => self.expr(value),
            StmtKind::Set { place, value } | StmtKind::RevAssign { place, value } => {
                self.expr(place);
                self.expr(value);
            }
            StmtKind::If { arms, else_ } => {
                for (c, b) in arms {
                    self.expr(c);
                    self.block(b);
                }
                if let Some(b) = else_ {
                    self.block(b);
                }
            }
            StmtKind::For { iter, body, .. } => {
                self.expr(iter);
                self.block(body);
            }
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            StmtKind::Trial { body, otherwise } => {
                self.block(body);
                if let Some(b) = otherwise {
                    self.block(b);
                }
            }
            StmtKind::Hold(b) | StmtKind::Draft(b) | StmtKind::Apply { body: b, .. } => self.block(b),
            StmtKind::During(d) => self.deferred(|s| s.block(&d.body)),
            StmtKind::Reweave(ops) => {
                for op in ops {
                    if let ReweaveOp::Replace { with, .. } | ReweaveOp::Insert(with) = op {
                        self.expr(with);
                    }
                }
            }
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
            StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        if self.lambda == 0 && self.typed.field_writes.contains(&key(e)) {
            self.facts.writes = true;
        }
        match &e.kind {
            ExprKind::Weave(_) => {
                if self.together > 0 {
                    self.together_weaves.push(e.pos);
                }
                self.wait(e.pos, "织入线");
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
            ExprKind::Record { fields, .. } => fields.iter().for_each(|(_, x)| self.expr(x)),
            ExprKind::Lambda { body, .. } => {
                self.lambda += 1;
                self.expr(body);
                self.lambda -= 1;
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for a in arms {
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
                    Some(Callee::Iface { .. }) => self.wait(e.pos, "调用依赖的成员"),
                    Some(Callee::Tool { .. }) => self.wait(e.pos, "调用工具"),
                    Some(Callee::Item { file, item, .. }) => self.call(e.pos, FnKey::Item { file: *file, item: *item }),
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
                    s.expr(call);
                    within.iter().for_each(|x| s.expr(x));
                    s.wait(e.pos, "pay");
                });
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
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Qty { .. } | ExprKind::Char(_) | ExprKind::Bool(_) | ExprKind::Unit | ExprKind::SelfRef | ExprKind::Name(_) => {}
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

pub fn analyze(w: &World, typed: &Typed, files: &[FileId]) -> (HashSet<FnKey>, Vec<(FileId, Diag)>) {
    let mut facts: HashMap<FnKey, Facts> = HashMap::new();
    let mut sites: Vec<(FileId, Pos, Site)> = Vec::new();
    let mut together_calls: Vec<(FileId, Pos, FnKey)> = Vec::new();
    let mut together_weaves: Vec<(FileId, Pos)> = Vec::new();
    // `std.testing` 的 `call_raw`、`remove` 是测试用的宿主操作（xir.md 14.2），会等待。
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
                    sc.block(&fd.body);
                    if fd.native && testing == Some(w.files[f].module) && fd.owner.is_none() {
                        match fd.sig.name.name.as_str() {
                            "call_raw" => waiting_natives.push(FnKey::Item { file: f, item: i }),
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
                ItemKind::Strand(s) => {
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
                                ms.block(&a.backward);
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
                                false
                            }
                            MemberKind::Keep(v) => {
                                ms.expr(&v.init);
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
                                ms.ctx = "lambda";
                                false
                            }
                            MemberKind::Need(_) | MemberKind::Give(_) => false,
                        };
                        sites.extend(ms.sites.drain(..).map(|(p, s)| (f, p, s)));
                        together_calls.extend(ms.together_calls.drain(..).map(|(p, k)| (f, p, k)));
                        together_weaves.extend(ms.together_weaves.drain(..).map(|p| (f, p)));
                        if mine {
                            facts.insert(k, ms.facts);
                        }
                    }
                }
                _ => {}
            }
            sites.extend(sc.sites.drain(..).map(|(p, s)| (f, p, s)));
            together_calls.extend(sc.together_calls.drain(..).map(|(p, k)| (f, p, k)));
            together_weaves.extend(sc.together_weaves.drain(..).map(|p| (f, p)));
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

    let mut diags = Vec::new();
    for (f, pos, site) in sites {
        let msg = match site {
            Site::Wait(what, ctx) => (format!("{ctx} 里不能有等待点（{what}）"), ctx),
            Site::Call(k, ctx) if may.contains(&k) => (format!("{ctx} 里调用了会等待的函数 `{}`", fn_name(w, k)), ctx),
            Site::Call(..) => continue,
        };
        let (msg, ctx) = msg;
        let hint = if ctx == "migrate" {
            "migrate 在换线的过程中执行，不能停下来等（types.md 9.5）"
        } else {
            "通过函数值调用时不会停下来等（concurrency.md 第 3 节）：把这段写成一个 fn 直接调用，或者先在外面算好再传进 lambda"
        };
        diags.push((f, Diag::new("X0442", pos.line, pos.col, msg).hint(hint)));
    }
    // 测试按顺序装配（xir.md 14.2）：together 的项里不能织入、拆出线。
    let x0474 = |pos: Pos, what: &str| {
        Diag::new("X0474", pos.line, pos.col, format!("together 的各项同时进行，不能在里面{what}"))
            .hint("测试按顺序装配：先在外面织入、拆出，together 里只调用工具和接口（testing.md 3.1）")
    };
    for (f, pos) in together_weaves {
        diags.push((f, x0474(pos, "织入线（weave）")));
    }
    for (f, pos, k) in &together_calls {
        if Some(*k) == testing_remove {
            diags.push((*f, x0474(*pos, "拆出线（testing.remove）")));
        }
    }
    // 直接写在项里的修改类型检查已经报过；这里报经由调用的。
    for (f, pos, k) in together_calls {
        if writes.contains(&k) {
            diags.push((
                f,
                Diag::new("X0430", pos.line, pos.col, format!("together 的各项同时进行，不能调用会修改线的字段的 `{}`", fn_name(w, k)))
                    .hint("让每一项只返回结果，等 together 结束后再统一修改"),
            ));
        }
    }
    (may, diags)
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
