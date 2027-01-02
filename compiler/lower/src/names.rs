//! 代码里出现的名字：闭包要捕获哪些，哪些只用一次（moves.rs）。

use std::collections::{HashMap, HashSet};

use x_syntax::ast::{ArmBody, Block, Expr, ExprKind, Pattern, Stmt, StmtKind, StrSeg};

/// 出现的一个名字：在哪里用到，或者声明了一个 `const`。
enum Seen<'e> {
    Use(&'e str),
    Const(&'e str),
}

/// 从左到右走一遍。`region`：在哪一段“可能执行好几次，或者以后才执行”的代码里（循环体、lambda、撤销等），`0` 是最外面。
struct Walk<'f> {
    region: usize,
    regions: usize,
    each: &'f mut dyn FnMut(Seen, usize),
}

impl Walk<'_> {
    fn apart(&mut self, f: impl FnOnce(&mut Self)) {
        self.regions += 1;
        let was = std::mem::replace(&mut self.region, self.regions);
        f(self);
        self.region = was;
    }

    fn exprs<'e>(&mut self, xs: impl IntoIterator<Item = &'e Expr>) {
        xs.into_iter().for_each(|x| self.expr(x));
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Name(n) => (self.each)(Seen::Use(n), self.region),
            ExprKind::Str(segs) => {
                for s in segs {
                    if let StrSeg::Interp(x) = s {
                        self.expr(x);
                    }
                }
            }
            ExprKind::Paren(x) | ExprKind::Do(x) | ExprKind::Reweave(x) | ExprKind::Unary { operand: x, .. } | ExprKind::Field { base: x, .. } => self.expr(x),
            ExprKind::List(xs) => self.exprs(xs),
            ExprKind::Replace(deps) => self.exprs(deps.iter().map(|(_, x)| x)),
            ExprKind::Plug(ops) => self.exprs(ops.iter().map(|(_, x)| x)),
            ExprKind::Record { fields, rest, .. } => self.exprs(rest.iter().map(Box::as_ref).chain(fields.iter().map(|(_, x)| x))),
            ExprKind::Lambda { body, .. } => self.apart(|me| me.expr(body)),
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
                    self.pat(&a.pat);
                    self.exprs(a.guard.as_ref());
                    match &a.body {
                        ArmBody::Expr(x) => self.expr(x),
                        ArmBody::Block(b) => self.block(b),
                    }
                }
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                self.exprs(args.iter().map(|a| &a.value));
            }
            ExprKind::Index { base, args } => {
                self.expr(base);
                self.exprs(args);
            }
            ExprKind::Try { inner, context } => {
                self.expr(inner);
                self.exprs(context.as_deref());
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::WaitField { field, old, within } => self.apart(|me| {
                me.expr(field);
                me.expr(old);
                me.exprs(within.as_deref());
            }),
            ExprKind::Pay { call, within } => self.apart(|me| {
                me.expr(call);
                me.exprs(within);
            }),
            ExprKind::Fire { action, compensate } => self.apart(|me| {
                me.expr(action);
                me.exprs(compensate.as_deref());
            }),
            ExprKind::Together(items) => self.apart(|me| me.exprs(items.iter().map(|(_, x)| x))),
            ExprKind::TogetherFor { iter, limit, body, .. } => {
                self.expr(iter);
                self.exprs(limit.as_deref());
                self.apart(|me| me.expr(body));
            }
            _ => {}
        }
    }

    fn pat(&mut self, p: &Pattern) {
        self.exprs(p.lits());
        p.parts().into_iter().for_each(|x| self.pat(x));
    }

    fn block(&mut self, b: &Block) {
        self.stmts(&b.stmts);
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            match &s.kind {
                StmtKind::Unpack { pat, value } => {
                    self.expr(value);
                    self.pat(pat);
                }
                StmtKind::Const(c) => {
                    (self.each)(Seen::Const(&c.name.name), self.region);
                    self.expr(&c.value);
                    if let Some(e) = &c.else_ {
                        self.block(&e.body);
                    }
                }
                StmtKind::Var { value, .. } => self.expr(value),
                StmtKind::Set { place, value } | StmtKind::RevAssign { place, value } => {
                    self.expr(place);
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
                    self.expr(&f.iter);
                    if let Some(step) = &f.step {
                        self.expr(step);
                    }
                    self.apart(|me| me.block(&f.body));
                }
                StmtKind::While { cond, body, .. } => self.apart(|me| {
                    me.expr(cond.value());
                    me.block(body);
                }),
                StmtKind::Trial { body, otherwise } => {
                    self.block(body);
                    if let Some(o) = otherwise {
                        self.block(o);
                    }
                }
                StmtKind::Return(Some(e)) | StmtKind::Require(e) | StmtKind::Expect(e) | StmtKind::Wait(e) => self.expr(e),
                StmtKind::Fire { action, compensate, .. } => self.apart(|me| {
                    me.expr(action);
                    me.exprs(compensate);
                }),
                StmtKind::Hold(b) => self.block(b),
                StmtKind::Draft(b) | StmtKind::Apply { body: b, .. } => self.apart(|me| me.block(b)),
                StmtKind::During(d) => self.apart(|me| me.block(&d.body)),
                StmtKind::Expr { expr, undo } => {
                    self.expr(expr);
                    if let Some(u) = undo {
                        self.apart(|me| me.expr(u));
                    }
                }
                _ => {}
            }
        }
    }
}

fn walk(each: &mut dyn FnMut(Seen, usize), f: impl FnOnce(&mut Walk)) {
    f(&mut Walk { region: 0, regions: 0, each });
}

fn collect(out: &mut HashSet<String>, f: impl FnOnce(&mut Walk)) {
    walk(
        &mut |s, _| {
            if let Seen::Use(n) = s {
                out.insert(n.to_string());
            }
        },
        f,
    );
}

/// 表达式里出现的名字（不区分遮蔽，宁多勿少）。
pub fn names_expr(e: &Expr, out: &mut HashSet<String>) {
    collect(out, |w| w.expr(e));
}

pub fn names_block(b: &Block, out: &mut HashSet<String>) {
    collect(out, |w| w.block(b));
}

/// 在绑定所在的块内逆序收集最后一次使用。嵌套的分支、循环和捕获都算作整条语句的使用。
pub fn uses(b: &Block) -> HashMap<String, (usize, usize)> {
    let mut uses = HashMap::new();
    for (i, s) in b.stmts.iter().enumerate().rev() {
        walk(&mut |seen, _| {
            if let Seen::Use(n) = seen {
                uses.entry(n.to_owned()).or_insert((i, i)).0 = i;
            }
        }, |w| w.stmts(std::slice::from_ref(s)));
    }
    uses
}

/// 表达式里只出现一次、最多执行一次的名字。
pub fn once_in(e: &Expr) -> HashSet<String> {
    let mut seen: HashMap<String, bool> = HashMap::new();
    walk(
        &mut |s, region| {
            if let Seen::Use(n) = s {
                seen.entry(n.to_string()).and_modify(|once| *once = false).or_insert(region == 0);
            }
        },
        |w| w.expr(e),
    );
    seen.into_iter().filter(|(_, once)| *once).map(|(n, _)| n).collect()
}

/// 一个函数体里，声明以后只用一次、而且和声明在同一段代码里的 `const`：用到的那一次就是最后一次。
pub fn used_once(b: &Block) -> HashSet<String> {
    // 名字 → 声明在哪几段、用在哪几段。
    let mut seen: HashMap<String, (Vec<usize>, Vec<usize>)> = HashMap::new();
    walk(
        &mut |s, region| match s {
            Seen::Const(n) => seen.entry(n.to_string()).or_default().0.push(region),
            Seen::Use(n) => seen.entry(n.to_string()).or_default().1.push(region),
        },
        |w| w.block(b),
    );
    seen.into_iter().filter(|(_, (at, uses))| at.len() == 1 && at == uses).map(|(n, _)| n).collect()
}
