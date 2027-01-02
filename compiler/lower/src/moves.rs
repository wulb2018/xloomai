//! 少复制：没有别的名字在用的值，直接交出去（spec/types.md 7.2）。
//!
//! 列表、映射和含有它们的记录放进别处时要复制，不然两个名字会共用一份。下面几种情况原来的名字以后不再用，不用复制：
//!
//! - `return` 里只出现一次的局部名字（[`Fl::return_moves`]）；
//! - 只用一次的 `const`（`Bind::once`）；
//! - 函数的返回值，如果这个函数每次都交出新做的值（[`Cx::gives_new`]）。
//!
//! `gives_new` 只看写法，是一种估计。估计“是”的函数，返回时发现值不是新做的就补一次复制，所以估错了也不会出错。

use std::collections::{HashMap, HashSet};

use x_sema::typed::{key, Callee, FnKey, Ref};
use x_syntax::ast::{ArmBody, Block, Expr, ExprKind, FnDecl, ItemKind, MemberKind, Stmt, StmtKind};

use crate::body::{Bind, Fl, Local, Own, TryMode, Val};
use crate::cx::{Cx, Job};
use crate::names::once_in;

impl<'w> Cx<'_, '_, 'w> {
    /// 这个函数每次返回的都是新做的值：和任何名字、字段都不共用内存。调用方可以直接收下，不用复制。
    pub fn gives_new(&mut self, job: &Job) -> bool {
        if !self.v2 {
            return false;
        }
        let k = match job {
            Job::Item { file, item, .. } | Job::ItemStep { file, item, .. } => FnKey::Item { file: *file, item: *item },
            Job::Member { idx } | Job::MemberStep { idx } => {
                let Some(st) = &self.st else { return false };
                FnKey::Member { file: st.file, strand: st.item, member: *idx }
            }
            _ => return false,
        };
        let ret = self.job_sig(job).0.ret;
        self.tys.has_mut_heap(&ret) && self.new_from(k)
    }

    fn new_from(&mut self, k: FnKey) -> bool {
        if let Some(&r) = self.news.get(&k) {
            return r;
        }
        // 递归调用自己时先当作“是”。
        self.news.insert(k, true);
        let r = match self.body_of(k) {
            Some((body, native)) => native || self.all_new(k, body),
            None => false,
        };
        self.news.insert(k, r);
        r
    }

    fn body_of(&self, k: FnKey) -> Option<(&'w Block, bool)> {
        let item = |file: usize, i: usize| self.w.files[file].ast.as_ref().map(|a| &a.items[i].kind);
        let of = |f: &'w FnDecl| Some((&f.body, f.native));
        match k {
            FnKey::Item { file, item: i } => match item(file, i)? {
                ItemKind::Fn(f) => of(f),
                ItemKind::Act(a) => Some((&a.forward, false)),
                _ => None,
            },
            FnKey::Member { file, strand, member } => match item(file, strand)? {
                ItemKind::Strand(s) => match &s.members[member].kind {
                    MemberKind::Fn(f) => of(f),
                    MemberKind::Act(a) => Some((&a.forward, false)),
                    MemberKind::Tool(t) => Some((&t.body, false)),
                    _ => None,
                },
                _ => None,
            },
        }
    }

    fn all_new(&mut self, k: FnKey, body: &'w Block) -> bool {
        let mut f = Found::default();
        f.block(body);
        f.returns.iter().all(|e| self.is_new(k, &f, e, 0))
    }

    /// `depth`：顺着 `const` 找了几层，互相引用的名字（写错的程序）不会转圈。
    fn is_new(&mut self, k: FnKey, f: &Found<'w>, e: &'w Expr, depth: usize) -> bool {
        let new = |me: &mut Self, x: &'w Expr| me.is_new(k, f, x, depth);
        match &e.kind {
            ExprKind::Paren(x) | ExprKind::Do(x) | ExprKind::Try { inner: x, .. } | ExprKind::Fire { action: x, .. } | ExprKind::Pay { call: x, .. } => new(self, x),
            // 位置里读出来的，`return` 时会复制一份。
            ExprKind::Field { base, .. } if matches!(base.kind, ExprKind::SelfRef) => true,
            ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => new(self, base),
            ExprKind::Record { .. } => true,
            ExprKind::Name(n) => {
                if f.vars.contains(n.as_str()) {
                    return true;
                }
                if let Some(vs) = f.consts.get(n.as_str()) {
                    return depth < 8 && vs.iter().all(|v| self.is_new(k, f, v, depth + 1));
                }
                match self.typed.refs.get(&key(e)) {
                    Some(Ref::Member(m)) => self.st.as_ref().is_some_and(|s| s.fields.contains_key(m)),
                    Some(Ref::None | Ref::Variant { .. }) => true,
                    _ => false,
                }
            }
            ExprKind::If { arms, else_ } => arms.iter().all(|(_, x)| new(self, x)) && new(self, else_),
            ExprKind::Match { arms, .. } => arms.iter().all(|a| match &a.body {
                ArmBody::Expr(x) => new(self, x),
                ArmBody::Block(_) => true,
            }),
            ExprKind::Call { callee, args } => match self.typed.calls.get(&key(e)) {
                Some(Callee::Item { file, item, .. }) => {
                    let k = FnKey::Item { file: *file, item: *item };
                    self.new_from(k)
                }
                Some(Callee::Member(m)) => match k {
                    FnKey::Member { file, strand, .. } => self.new_from(FnKey::Member { file, strand, member: *m }),
                    _ => false,
                },
                Some(Callee::Builtin(n)) => match n.as_str() {
                    // 取出来的一项还在原来的列表里：原来的列表没人用了，才算新的。
                    "first" | "last" | "get" | "find" | "min_by" | "max_by" | "min" | "max" => match &callee.kind {
                        ExprKind::Field { base, .. } => new(self, base),
                        _ => false,
                    },
                    "unwrap_or" => match &callee.kind {
                        ExprKind::Field { base, .. } => new(self, base) && args.iter().all(|a| new(self, &a.value)),
                        _ => false,
                    },
                    _ => true,
                },
                Some(Callee::Distinct(_)) => args.iter().all(|a| new(self, &a.value)),
                Some(_) => true,
                None => false,
            },
            _ => true,
        }
    }
}

/// 函数体里的 `return`、`var` 和 `const`。
#[derive(Default)]
struct Found<'w> {
    returns: Vec<&'w Expr>,
    vars: HashSet<&'w str>,
    consts: HashMap<&'w str, Vec<&'w Expr>>,
}

impl<'w> Found<'w> {
    fn block(&mut self, b: &'w Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
    }

    fn arms(&mut self, e: &'w Expr) {
        if let ExprKind::If { arms, else_ } = &e.kind {
            for (_, x) in arms {
                self.arms(x);
            }
            self.arms(else_);
        }
        if let ExprKind::Match { arms, .. } = &e.kind {
            for a in arms {
                match &a.body {
                    ArmBody::Expr(x) => self.arms(x),
                    ArmBody::Block(b) => self.block(b),
                }
            }
        }
    }

    fn stmt(&mut self, s: &'w Stmt) {
        match &s.kind {
            StmtKind::Return(Some(e)) => {
                self.returns.push(e);
                self.arms(e);
            }
            StmtKind::Var { name, value, .. } => {
                self.vars.insert(&name.name);
                self.arms(value);
            }
            StmtKind::Const(c) => {
                self.consts.entry(&c.name.name).or_default().push(&c.value);
                self.arms(&c.value);
                if let Some(e) = &c.else_ {
                    self.block(&e.body);
                }
            }
            StmtKind::Unpack { value: e, .. } | StmtKind::Set { value: e, .. } | StmtKind::Expr { expr: e, .. } => self.arms(e),
            StmtKind::If { arms, else_ } => {
                arms.iter().for_each(|(_, b)| self.block(b));
                else_.iter().for_each(|b| self.block(b));
            }
            StmtKind::For(f) => self.block(&f.body),
            StmtKind::While { body, .. } | StmtKind::Hold(body) => self.block(body),
            StmtKind::Trial { body, otherwise } => {
                self.block(body);
                otherwise.iter().for_each(|b| self.block(b));
            }
            _ => {}
        }
    }
}

impl Fl<'_, '_, '_, '_> {
    /// 即使跨过等待点，拆值时也要改原来的盒子，不能改帧中绑定的副本。
    pub fn note_box(&mut self, v: Val) {
        let Val::M(a) = v else { return };
        let at = if self.frame.is_some() {
            let slot = self.storage(&x_sema::ty::Ty::Int(x_sema::ty::IntK::I64));
            let dst = self.local_addr(&slot).unwrap();
            self.b.store(a, dst, 0);
            slot
        } else {
            Local::Val(v)
        };
        self.scopes.last_mut().unwrap().last_mut().unwrap().piece = Some(at);
    }

    pub fn mark_parts(&mut self, loan: Option<String>, source: &Expr) {
        if path(source) != loan.as_deref() {
            for b in self.scopes.last_mut().unwrap() {
                b.piece = None;
            }
        }
        self.mark_loan(loan);
    }

    /// 只在本次绑定的块内拆值。回边会重新绑定，别的块借来的名字一律保留。
    /// 根在绑定后已经出现过时也保留，避免把旧借用误认为新值的一部分。
    pub fn take_part(&mut self, s: &Stmt, i: usize, uses: Option<&HashMap<String, (usize, usize)>>) -> bool {
        if !self.cx.v2 || !self.trials.is_empty() || !matches!(self.try_, TryMode::Return) {
            return false;
        }
        let (place, mut value) = match &s.kind {
            StmtKind::Set { place, value } => (Some(place), value),
            StmtKind::Return(Some(e)) => (None, e),
            _ => return false,
        };
        let Some(n) = path(value) else { return false };
        let Some(b) = self.lookup(n) else { return false };
        let name = b.loan.as_deref().unwrap_or(n);
        let Some(root) = self.lookup(name) else { return false };
        if root.mine.is_none() || (place.is_none() && root.level != 0) { return false }
        if let Some(lhs) = place {
            if !matches!(&lhs.kind, ExprKind::Name(x) if x == name) || root.limit.is_some() { return false }
        }
        let ty = place.map_or_else(|| self.ret_ty.clone(), |_| root.ty.clone());
        if self.ty_of(value) != ty || self.want_of(value).is_some_and(|w| w != ty) || !self.cx.tys.has_box(&ty) { return false }
        let mut fields = Vec::new();
        loop {
            match &value.kind {
                ExprKind::Paren(e) => value = e,
                ExprKind::Field { base, name } => {
                    if self.cx.typed.refs.contains_key(&key(value)) { return false }
                    let info = self.cx.tys.info(&self.ty_of(base));
                    let crate::layout::Shape::Record(fs) = &info.shape else { return false };
                    let Some(f) = fs.iter().find(|f| f.name == name.name) else { return false };
                    fields.push((f.offset(), f.boxed));
                    value = base;
                }
                _ => break,
            }
        }
        if b.loan.is_none() && fields.is_empty() { return false }
        if b.loan.is_some() && b.piece.is_none() { return false }
        for (depth, scope) in self.scopes.iter().rev().enumerate() {
            for other in scope.iter().filter(|o| o.loan.as_deref() == Some(name)) {
                let Some(u) = uses else { return false };
                if depth != 1 || u.get(name).is_some_and(|&(first, _)| first < i)
                    || u.get(&other.name).is_some_and(|&(_, last)| last > i) {
                    return false;
                }
            }
        }
        let was = self.mark(s.pos);
        let dst = self.local_addr(&root.local).unwrap();
        let mut src = match &b.piece {
            Some(Local::Val(Val::M(a))) => *a,
            Some(slot) => {
                let p = self.local_addr(slot).unwrap();
                self.b.load(x_xir::MType::Ptr, p, 0)
            }
            None => dst,
        };
        for (offset, boxed) in fields.into_iter().rev() {
            src = self.part_addr(src, offset, boxed);
        }
        let info = self.cx.tys.info(&ty);
        let t = self.b.slot(info.size(), info.align());
        self.b.memcpy(t, src, info.size());
        if place.is_some() {
            self.b.memset0(src, info.size());
            self.free_mine(&root, dst, &ty);
            self.b.memcpy(dst, t, info.size());
        } else {
            if let Some(a) = self.ret_limit.clone() {
                self.check_written(Val::M(t), &ty, Some(&a), "the return value");
            }
            self.finish_return(Val::M(t), &ty, s.pos, true);
        }
        self.b.at = was;
        true
    }

    /// 仅在右侧的直接构造位置使用，赋值成功前不清空原槽。
    pub fn transfer(&self, place: &Expr, value: &Expr, own: Own) -> Option<String> {
        let mut lhs = place;
        while let ExprKind::Paren(x) = &lhs.kind {
            lhs = x;
        }
        let ExprKind::Name(n) = &lhs.kind else { return None };
        let b = self.lookup(n)?;
        if !b.mutable || !own_copy(&b) || self.level_own(b.level) != own || self.borrowed(n)
            || !self.trials.is_empty() || !once_in(value).contains(n) {
            return None;
        }
        Some(n.clone())
    }

    /// `return e` 以后局部的名字都不再用：`e` 里只出现一次、内容不和别人共用的，直接交出去。
    pub fn return_moves(&self, e: &Expr) -> HashSet<String> {
        if !self.cx.v2 {
            return HashSet::new();
        }
        let mut names = once_in(e);
        names.retain(|n| !self.borrowed(n) && self.lookup(n).is_some_and(|b| own_copy(&b)));
        if !names.is_empty() {
            // `return xs.pop()`：还要在原来的位置上改。
            let changed = self.changed_by([e]).names;
            names.retain(|n| !changed.contains(n));
        }
        names
    }
}

fn path(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Name(n) => Some(n),
        ExprKind::Paren(x) | ExprKind::Field { base: x, .. } => path(x),
        _ => None,
    }
}

/// 名字的内容是单独的一份。`var` 声明、赋值时都复制过；`(var p: T)` 接收者是调用方的。
fn own_copy(b: &Bind) -> bool {
    match b.local {
        Local::Recv { .. } => false,
        _ => b.mutable || b.unique,
    }
}
