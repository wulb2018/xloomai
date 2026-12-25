//! OS1：在普通类型检查之后检查 resource 绑定（spec/types.md）。编号只能直接用在原依赖上，
//! 在构造容器、泛型实参或普通别名之前就拦住泄漏。普通 const 沿用原规则。
use std::collections::HashMap;

use super::{diag, strip_paren};
use crate::load::ModId;
use crate::typed::{key, Callee, Key, Ref, Typed};
use x_syntax::ast::*;
use x_syntax::Diag;

pub(super) fn check(block: &Block, typed: &Typed, modules: &HashMap<String, ModId>, diags: &mut Vec<Diag>) {
    Check { typed, modules, diags, bindings: Vec::new(), flow: Flow::default(), loops: Vec::new(), fence: 0, resource_it: false }.block(block);
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Live,
    Socket,
    Reader,
}

impl Kind {
    fn borrows(self, method: &str) -> bool {
        match self {
            Self::Live => method == "next",
            Self::Socket => matches!(method, "next" | "send"),
            Self::Reader => matches!(method, "read" | "read_at" | "position" | "set_position"),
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
    breaks: Flow,
    repeats: Flow,
}

struct Check<'a, 't> {
    typed: &'t Typed,
    modules: &'t HashMap<String, ModId>,
    diags: &'t mut Vec<Diag>,
    bindings: Vec<Resource<'a>>,
    flow: Flow,
    loops: Vec<Loop>,
    // 延迟执行、并发分支等上下文不能捕获外面的引用。
    fence: usize,
    resource_it: bool,
}

impl<'a> Check<'a, '_> {
    // 不能仅按方法名识别。只认标准库的接口和同一个直接 need 键。
    fn operation(&self, e: &'a Expr) -> Option<(&'a str, Kind, &'a str)> {
        let Callee::Iface { iface, .. } = self.typed.calls.get(&key(e))? else {
            return None;
        };
        let kind = match iface.name.as_str() {
            "Live" if self.modules.get("net") == Some(&iface.m) => Kind::Live,
            "Socket" if self.modules.get("net") == Some(&iface.m) => Kind::Socket,
            "Readers" if self.modules.get("system") == Some(&iface.m) => Kind::Reader,
            _ => return None,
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
            if matches!((kind, op), (Kind::Live, "open" | "open_send") | (Kind::Socket, "connect") | (Kind::Reader, "open")) {
                self.bindings.push(Resource { binding, provider, kind });
                return;
            }
        }
        self.diags.push(
            diag("X0713", value.pos, "resource 要直接取得标准依赖打开的连接或文件读取器")
                .hint("用 `resource s = live.open(req)?`、`resource f = files.open(path)?` 或带 else 的写法。open_send 和 connect 要用 fire、? 和 compensate。普通值用 const"),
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
            self.diags.push(diag("X0714", pos, format!("这里不能捕获外层的资源 `{n}`")).hint("在原调用中使用资源。需要跨作用域的数据，请先取出普通值"));
        } else if let Some(at) = self.flow.closed.get(&id) {
            self.diags.push(
                diag("X0715", pos, format!("资源 `{n}` 在到达这里的路径上可能已关闭"))
                    .hint(format!("第 {} 行关闭了它。把使用移到 close 之前，或让已关闭的分支提前返回", at.line)),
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

    fn loop_body(&mut self, body: &'a Block) {
        let mut exit = self.flow.clone(); // 可能一次也不执行
        self.loops.push(Loop { breaks: Flow::unreachable(), repeats: Flow::unreachable() });
        self.block(body);
        let Loop { breaks, mut repeats } = self.loops.pop().unwrap();
        repeats.join(&self.flow);
        for r in &self.bindings {
            let id = key(r.binding);
            if let Some(&at) = repeats.closed.get(&id).filter(|_| !exit.closed.contains_key(&id)) {
                self.diags.push(
                    diag("X0715", at, format!("下一轮循环可能再次使用已关闭的资源 `{}`", r.binding.name))
                        .hint("把 close 放在循环之后，或在关闭的分支里 break 或 return"),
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
                    self.expr(cond);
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
            StmtKind::While { cond, body } | StmtKind::For { iter: cond, body, .. } => {
                self.expr(cond);
                self.loop_body(body);
            }
            StmtKind::Break | StmtKind::Continue => {
                if let Some(lp) = self.loops.last_mut() {
                    if matches!(&s.kind, StmtKind::Break) {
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
            StmtKind::Var { value, .. } | StmtKind::Provide { value, .. } | StmtKind::Wait(value) | StmtKind::Require(value) | StmtKind::Expect(value) => {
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
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                let before = self.flow.clone();
                let mut out = Flow::unreachable();
                for arm in arms {
                    self.flow = before.clone();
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
            _ => self.lookup(value).filter(|&i| matches!(self.bindings[i].kind, Kind::Socket | Kind::Reader)),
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
                    self.diags.push(diag("X0714", pos, format!("资源 `{}` 只能交回打开它的依赖 `{}`", r.binding.name, r.provider)));
                    continue;
                }
                match verb {
                    _ if kind.borrows(verb) => self.access(i, pos, false),
                    "close" if statement => self.access(i, pos, true),
                    "close" => self.diags.push(diag("X0714", pos, "关闭资源要单独写成一条语句")),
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
                    self.diags.push(diag("X0714", e.pos, "不能在 compensate 中捕获刚打开的资源 it"));
                } else if self.lookup(e).is_some() {
                    self.diags.push(
                        diag("X0714", e.pos, format!("资源 `{n}` 不能作为普通值使用"))
                            .hint("不能复制、保存、返回或提取编号。向打开它的依赖借用，或只取状态码和响应头"),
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
            ExprKind::Record { fields, .. } | ExprKind::Replace(fields) => fields.iter().for_each(|(_, x)| self.expr(x)),
            ExprKind::Plug(ops) => ops.iter().for_each(|(_, x)| self.expr(x)),
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for arm in arms {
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
