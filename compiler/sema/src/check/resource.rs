//! OS1：在普通类型检查之后检查 resource 绑定（spec/types.md）。编号只能直接用在原依赖上，
//! 在构造容器、泛型实参或普通别名之前就拦住泄漏。普通 const 沿用原规则。
use std::collections::{HashMap, HashSet};

use super::{diag, strip_paren, Ctx, DefKind, Fx, Ty, TypeId, I64};
use crate::typed::{key, Callee, Key, Ref, Typed};
use x_syntax::ast::*;
use x_syntax::Diag;

impl Fx<'_, '_> {
    pub(super) fn resource_protocol(&mut self, iface: &Interface) {
        let mut methods = Vec::new();
        for member in &iface.members {
            let Sig::Fn(f) = &member.sig else {
                self.report(diag("X0716", member.pos, "a resource interface can only have fn members"));
                return;
            };
            let sig = self.fn_sig(self.f, f, &[]);
            methods.push((f, sig));
        }
        let handle = methods.iter().find_map(|(f, s)| match &s.ret {
            Ty::Res(ok, _) if f.name.name == "open" => match ok.as_ref() {
                Ty::Adt(id, args) if args.is_empty() && self.distinct_base(id) == Some(I64) => Some(id),
                _ => None,
            },
            _ => None,
        });
        let Some(id) = handle else {
            self.report(diag("X0716", iface.name.pos, "in a resource interface, open must return Result[Id, Error], where Id is a distinct I64"));
            return;
        };
        if !methods.iter().any(|(f, _)| f.name.name == "close") {
            self.report(diag("X0716", iface.name.pos, "a resource interface needs fn close(id: Id)"));
        }
        let mut seen = HashSet::new();
        for (f, s) in &methods {
            let (extra, result) = if f.name.name == "open" {
                let Ty::Res(_, err) = &s.ret else { continue };
                (&s.params[..], err.as_ref())
            } else {
                if !matches!(s.params.first(), Some((n, Ty::Adt(t, _))) if n == "id" && t == id) {
                    self.report(diag("X0716", f.name.pos, "the first parameter of a resource operation must be id, with the same type that open returns"));
                    continue;
                }
                if f.name.name == "close" && (s.params.len() != 1 || s.ret != Ty::Unit || !f.uses.is_empty()) {
                    self.report(diag("X0716", f.name.pos, "close takes only id, returns Unit and cannot declare effects"));
                }
                (&s.params[1..], &s.ret)
            };
            if extra.iter().any(|(_, ty)| self.contains_handle(ty, id, &mut seen)) || self.contains_handle(result, id, &mut seen) {
                self.report(diag("X0716", f.name.pos, "the resource id can only appear in the success value of open and in the id parameter of the other operations"));
                // 后续成员也可能经过同一种包装类型泄漏编号。
                seen.clear();
            }
        }
    }

    // 先检查每次实例化的实参，再按声明去重，避免递归记录无限展开。
    fn contains_handle(&mut self, ty: &Ty, handle: &TypeId, seen: &mut HashSet<TypeId>) -> bool {
        match ty {
            Ty::List(t) | Ty::Opt(t) | Ty::Preview(t) => self.contains_handle(t, handle, seen),
            Ty::Map(a, b) | Ty::Res(a, b) => self.contains_handle(a, handle, seen) || self.contains_handle(b, handle, seen),
            Ty::Union(ts) => ts.iter().any(|t| self.contains_handle(t, handle, seen)),
            Ty::Adt(id, args) => {
                if id == handle || args.iter().any(|t| self.contains_handle(t, handle, seen)) {
                    return true;
                }
                if !seen.insert(id.clone()) {
                    return false;
                }
                let Some(def) = self.cx.def(id.m, &id.name) else { return false };
                match def.kind {
                    DefKind::Record => self.record_fields(id, args).unwrap_or_default().iter().any(|(_, t)| self.contains_handle(t, handle, seen)),
                    DefKind::Choice => self.variants(id, args).unwrap_or_default().into_iter()
                        .flat_map(|(_, fs)| fs.unwrap_or_default()).any(|(_, t)| self.contains_handle(&t, handle, seen)),
                    DefKind::Distinct => self.distinct_base(id).is_some_and(|t| self.contains_handle(&t, handle, seen)),
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

pub(super) fn check(block: &Block, typed: &Typed, cx: &Ctx<'_>, diags: &mut Vec<Diag>) {
    Check { typed, cx, diags, bindings: Vec::new(), flow: Flow::default(), loops: Vec::new(), fence: 0, resource_it: false }.block(block);
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Live,
    Socket,
    Declared,
}

impl Kind {
    fn borrows(self, method: &str) -> bool {
        match self {
            Self::Live => method == "next",
            Self::Socket => matches!(method, "next" | "send"),
            Self::Declared => !matches!(method, "open" | "close"),
        }
    }
}

#[derive(Clone, Copy)]
struct Resource<'a> {
    binding: &'a Ident,
    provider: &'a str,
    kind: Kind,
}

// 到达这里的任一路径关闭了它，就不再保证可用。已返回的分支不参加汇合。
#[derive(Default, Clone)]
struct Flow {
    closed: HashMap<Key, Pos>,
    ended: bool,
}

impl Flow {
    fn unreachable() -> Self {
        Self { ended: true, ..Self::default() }
    }

    fn join(&mut self, other: &Self) {
        if !other.ended {
            self.ended = false;
            for (&id, &pos) in &other.closed {
                self.closed.entry(id).or_insert(pos);
            }
        }
    }
}

struct Loop {
    label: Option<String>,
    breaks: Flow,
    repeats: Flow,
}

struct Check<'a, 't> {
    typed: &'t Typed,
    cx: &'t Ctx<'t>,
    diags: &'t mut Vec<Diag>,
    bindings: Vec<Resource<'a>>,
    flow: Flow,
    loops: Vec<Loop>,
    // 延迟执行、并发分支等上下文不能捕获外面的引用。
    fence: usize,
    resource_it: bool,
}

impl<'a> Check<'a, '_> {
    // 旧网络接口保持原状，其它接口必须由声明方显式选择资源协议。
    fn operation(&self, e: &'a Expr) -> Option<(&'a str, Kind, &'a str)> {
        let Callee::Iface { iface, .. } = self.typed.calls.get(&key(e))? else {
            return None;
        };
        let kind = match iface.name.as_str() {
            "Live" if self.cx.w.std_mods.get("net") == Some(&iface.m) => Kind::Live,
            "Socket" if self.cx.w.std_mods.get("net") == Some(&iface.m) => Kind::Socket,
            _ => {
                let def = self.cx.def(iface.m, &iface.name)?;
                let ItemKind::Interface(i) = self.cx.item(&def) else { return None };
                if !i.resource {
                    return None;
                }
                Kind::Declared
            }
        };
        let ExprKind::Call { callee, .. } = &e.kind else {
            return None;
        };
        let ExprKind::Field { base, name } = &callee.kind else {
            return None;
        };
        let ExprKind::Name(provider) = &base.kind else {
            return None;
        };
        if !matches!(self.typed.refs.get(&key(&**base)), Some(Ref::Member(_))) {
            return None;
        }
        Some((provider, kind, &name.name))
    }

    fn acquire(&mut self, binding: &'a Ident, value: &'a Expr, has_else: bool) {
        let call = match &strip_paren(value).kind {
            ExprKind::Try { inner, .. } if !has_else => Some(strip_paren(inner)),
            _ if has_else => Some(strip_paren(value)),
            _ => None,
        };
        if let Some((provider, kind, op)) = call.and_then(|e| self.operation(e)) {
            if matches!((kind, op), (Kind::Live, "open" | "open_send") | (Kind::Socket, "connect") | (Kind::Declared, "open")) {
                self.bindings.push(Resource { binding, provider, kind });
                return;
            }
        }
        self.diags.push(
            diag("X0713", value.pos, "resource must take the resource directly from a resource interface or a standard network dependency")
                .hint("write `resource s = live.open(req)?`, `resource f = files.open(path)?` or a form with else. open_send and connect need fire, ? and compensate. For an ordinary value use const"),
        );
    }

    fn lookup(&self, e: &Expr) -> Option<usize> {
        let ExprKind::Name(n) = &strip_paren(e).kind else {
            return None;
        };
        self.bindings.iter().rposition(|r| r.binding.name == *n)
    }

    fn access(&mut self, i: usize, pos: Pos, close: bool) {
        let r = self.bindings[i];
        let n = &r.binding.name;
        let id = key(r.binding);
        if i < self.fence {
            self.diags.push(diag("X0714", pos, format!("the outer resource `{n}` cannot be captured here")).hint("use the resource in the call that opened it. If another scope needs data from it, take out an ordinary value first"));
        } else if let Some(at) = self.flow.closed.get(&id) {
            self.diags.push(
                diag("X0715", pos, format!("resource `{n}` may already be closed on a path that leads here"))
                    .hint(format!("line {} closes it. Use it before close, or return early from the branch that closed it", at.line)),
            );
        } else if close {
            self.flow.closed.insert(id, pos);
        }
    }

    fn block(&mut self, block: &'a Block) {
        let start = self.bindings.len();
        for s in &block.stmts {
            self.stmt(s);
        }
        for r in self.bindings.drain(start..) {
            self.flow.closed.remove(&key(r.binding));
        }
    }

    fn separate(&mut self, f: impl FnOnce(&mut Self)) {
        let old = self.fence;
        self.fence = self.bindings.len();
        let flow = self.flow.clone();
        f(self);
        self.flow = flow;
        self.fence = old;
    }

    fn loop_body(&mut self, label: &Option<Ident>, body: &'a Block) {
        let mut exit = self.flow.clone(); // 可能一次也不执行
        self.loops.push(Loop { label: label.as_ref().map(|id| id.name.clone()), breaks: Flow::unreachable(), repeats: Flow::unreachable() });
        self.block(body);
        let Loop { breaks, mut repeats, .. } = self.loops.pop().unwrap();
        repeats.join(&self.flow);
        for r in &self.bindings {
            let id = key(r.binding);
            if let Some(&at) = repeats.closed.get(&id).filter(|_| !exit.closed.contains_key(&id)) {
                self.diags.push(
                    diag("X0715", at, format!("the next round of the loop may use resource `{}` after it is closed", r.binding.name))
                        .hint("put close after the loop, or break or return in the branch that closes it"),
                );
            }
        }
        exit.join(&breaks);
        // 能走回循环头的路径若新关了外层资源，上面已经报错，不向循环外传播这一处错误。
        self.flow = exit;
    }

    fn stmt(&mut self, s: &'a Stmt) {
        match &s.kind {
            StmtKind::Const(c) => {
                self.expr(&c.value);
                if let Some(other) = &c.else_ {
                    let saved = self.flow.clone();
                    self.block(&other.body);
                    self.flow = saved; // else 不会继续往下执行
                }
                if s.resource {
                    self.acquire(&c.name, &c.value, c.else_.is_some());
                }
            }
            StmtKind::Fire { action, compensate, bind, after_quiet } => {
                if *after_quiet {
                    self.separate(|sc| sc.expr(action));
                } else {
                    self.expr(action);
                }
                if let Some(c) = compensate {
                    let old = self.resource_it;
                    self.resource_it = s.resource;
                    self.separate(|sc| sc.expr(c));
                    self.resource_it = old;
                }
                if let Some(b) = bind.as_ref().filter(|_| s.resource) {
                    self.acquire(b, action, false);
                }
            }
            StmtKind::If { arms, else_ } => {
                let mut out = Flow::unreachable();
                for (cond, block) in arms {
                    self.expr(cond.value());
                    let before = self.flow.clone();
                    self.block(block);
                    out.join(&self.flow);
                    self.flow = before;
                }
                if let Some(b) = else_ {
                    self.block(b);
                }
                out.join(&self.flow);
                self.flow = out;
            }
            StmtKind::While { label, cond, body } => {
                self.expr(cond.value());
                self.loop_body(label, body);
            }
            StmtKind::For(f) => {
                self.expr(&f.iter);
                if let Some(step) = &f.step {
                    self.expr(step);
                }
                self.loop_body(&f.label, &f.body);
            }
            StmtKind::Break(label) | StmtKind::Continue(label) => {
                if let Some(lp) = self.loops.iter_mut().rev().find(|lp| label.as_ref().is_none_or(|id| lp.label.as_ref() == Some(&id.name))) {
                    if matches!(&s.kind, StmtKind::Break(_)) {
                        lp.breaks.join(&self.flow);
                    } else {
                        lp.repeats.join(&self.flow);
                    }
                }
                self.flow.ended = true;
            }
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e);
                }
                self.flow.ended = true;
            }
            StmtKind::Expr { expr, undo } => {
                self.statement_expr(expr);
                if let Some(u) = undo {
                    self.separate(|sc| sc.expr(u));
                }
            }
            StmtKind::Set { place, value } | StmtKind::RevAssign { place, value } => {
                self.expr(place);
                self.expr(value);
            }
            StmtKind::Unpack { value, .. } | StmtKind::Var { value, .. } | StmtKind::Provide { value, .. } | StmtKind::Wait(value) | StmtKind::Require(value) | StmtKind::Expect(value) => {
                self.expr(value)
            }
            StmtKind::Hold(b) => self.block(b),
            StmtKind::During(d) => self.separate(|sc| sc.block(&d.body)),
            StmtKind::Draft(b) | StmtKind::Apply { body: b, .. } => self.separate(|sc| sc.block(b)),
            StmtKind::Trial { body, otherwise } => {
                self.separate(|sc| sc.block(body));
                if let Some(b) = otherwise {
                    self.separate(|sc| sc.block(b));
                }
            }
        }
    }

    fn statement_expr(&mut self, e: &'a Expr) {
        let e = strip_paren(e);
        match &e.kind {
            ExprKind::Call { callee, args } => {
                self.call(e, callee, args, true);
                if matches!(self.typed.calls.get(&key(e)), Some(Callee::Prelude(n)) if n == "fail") {
                    self.flow.ended = true;
                }
            }
            ExprKind::If { arms, else_ } => {
                let mut out = Flow::unreachable();
                for (c, x) in arms {
                    self.expr(c.value());
                    let before = self.flow.clone();
                    self.statement_expr(x);
                    out.join(&self.flow);
                    self.flow = before;
                }
                self.statement_expr(else_);
                self.flow.join(&out);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                let before = self.flow.clone();
                let mut out = Flow::unreachable();
                for arm in arms {
                    self.flow = before.clone();
                    if let Some(g) = &arm.guard {
                        self.expr(g);
                    }
                    match &arm.body {
                        ArmBody::Expr(e) => self.statement_expr(e),
                        ArmBody::Block(b) => self.block(b),
                    }
                    out.join(&self.flow);
                }
                self.flow = out;
            }
            _ => self.expr(e),
        }
    }

    // HTTP 用 reply.id，Socket 和 Readers 直接用绑定。编号只能作为 id 参数原样借出。
    fn argument(&self, value: &Expr) -> Option<usize> {
        match &strip_paren(value).kind {
            ExprKind::Field { base, name } if name.name == "id" => self.lookup(base).filter(|&i| self.bindings[i].kind == Kind::Live),
            _ => self.lookup(value).filter(|&i| self.bindings[i].kind != Kind::Live),
        }
    }

    fn call(&mut self, e: &'a Expr, callee: &'a Expr, args: &'a [Arg], statement: bool) {
        let op = self.operation(e);
        self.expr(callee);
        for a in args {
            let use_id = a.name.as_ref().map_or(args.len() == 1, |n| n.name == "id");
            if let (true, Some((provider, kind, verb)), Some(i)) = (use_id, op, self.argument(&a.value)) {
                let r = self.bindings[i];
                let pos = a.value.pos;
                if r.provider != provider || r.kind != kind {
                    self.diags.push(diag("X0714", pos, format!("resource `{}` can only go back to `{}`, the dependency that opened it", r.binding.name, r.provider)));
                    continue;
                }
                match verb {
                    _ if kind.borrows(verb) => self.access(i, pos, false),
                    "close" if statement => self.access(i, pos, true),
                    "close" => self.diags.push(diag("X0714", pos, "closing a resource must be a statement of its own")),
                    _ => self.expr(&a.value),
                }
            } else {
                self.expr(&a.value);
            }
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Name(n) => {
                if self.resource_it && n == "it" {
                    self.diags.push(diag("X0714", e.pos, "compensate cannot capture the resource it, which has just been opened"));
                } else if self.lookup(e).is_some() {
                    self.diags.push(
                        diag("X0714", e.pos, format!("resource `{n}` cannot be used as an ordinary value"))
                            .hint("its id cannot be copied, stored, returned or taken out. Lend it to operations of the same dependency, and pass on the ordinary data you get"),
                    );
                }
            }
            ExprKind::Field { base, name } => {
                if let Some(i) = self.lookup(base) {
                    if self.bindings[i].kind == Kind::Live && matches!(name.name.as_str(), "status" | "headers" | "is_ok" | "header") {
                        self.access(i, e.pos, false);
                        return;
                    }
                }
                self.expr(base);
            }
            ExprKind::Call { callee, args } => self.call(e, callee, args, false),
            ExprKind::Str(segs) => {
                for seg in segs {
                    if let StrSeg::Interp(x) = seg {
                        self.expr(x);
                    }
                }
            }
            ExprKind::List(xs) => xs.iter().for_each(|x| self.expr(x)),
            ExprKind::Record { fields, rest, .. } => {
                if let Some(old) = rest {
                    self.expr(old);
                }
                fields.iter().for_each(|(_, x)| self.expr(x));
            }
            ExprKind::Replace(fields) => fields.iter().for_each(|(_, x)| self.expr(x)),
            ExprKind::Plug(ops) => ops.iter().for_each(|(_, x)| self.expr(x)),
            ExprKind::If { arms, else_ } => {
                for (c, x) in arms {
                    self.expr(c.value());
                    self.expr(x);
                }
                self.expr(else_);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        self.expr(g);
                    }
                    match &arm.body {
                        ArmBody::Expr(x) => self.expr(x),
                        // 嵌入表达式的块可能被短路，不能在其中关掉外层引用。
                        ArmBody::Block(b) => self.separate(|sc| sc.block(b)),
                    }
                }
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } | ExprKind::Reweave(x) | ExprKind::Do(x) => self.expr(x),
            ExprKind::Index { base, args } | ExprKind::Pay { call: base, within: args } => {
                self.expr(base);
                args.iter().for_each(|x| self.expr(x));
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
                if let Some(t) = within {
                    self.expr(t);
                }
            }
            ExprKind::Lambda { body, .. } => self.separate(|sc| sc.expr(body)),
            ExprKind::Fire { action, compensate } => {
                self.expr(action);
                if let Some(c) = compensate {
                    self.separate(|sc| sc.expr(c));
                }
            }
            ExprKind::Together(items) => self.separate(|sc| items.iter().for_each(|(_, x)| sc.expr(x))),
            ExprKind::TogetherFor { iter, limit, body, .. } => {
                self.expr(iter);
                if let Some(n) = limit {
                    self.expr(n);
                }
                self.separate(|sc| sc.expr(body));
            }
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Qty { .. }
            | ExprKind::Char(_)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::SelfRef
            | ExprKind::Weave { .. } => {}
        }
    }
}
