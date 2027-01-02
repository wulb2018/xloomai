//! 正在用的值不能跟着原来的位置变（spec/types.md 7.2）。
//!
//! 从变量、字段里读出来的列表、记录、字符串，平时只传地址，不复制。如果用完以前它原来的位置可能被改
//! （后面的参数、被调用的函数、循环体里改了它，或者等待时别的调用改了线的字段），就先留一份。
//! 会改哪些名字由检查器算好（`x_sema::waits::Changes`）。

use x_sema::ty::Ty;
use x_sema::typed::{key, Callee, FnKey};
use x_sema::waits::Changes;
use x_syntax::ast::{Arg, Block, Expr, ExprKind};

use crate::body::{Fl, Local, Val, V};
use crate::cx::Job;
use crate::expr::arg_for;

/// `e` 的值在哪个变量、字段里面：`a.b[i]`、`a.first()`、`a.get(k)?` 都在 `a` 里。
pub(crate) fn root<'e>(fl: &Fl, e: &'e Expr) -> Option<&'e str> {
    match &e.kind {
        ExprKind::Name(n) => Some(n),
        ExprKind::Field { base, name } if matches!(base.kind, ExprKind::SelfRef) => Some(&name.name),
        ExprKind::Field { base, .. } | ExprKind::Index { base, .. } | ExprKind::Paren(base) => root(fl, base),
        ExprKind::Try { inner, .. } => root(fl, inner),
        ExprKind::Call { callee, .. } if matches!(fl.cx.typed.calls.get(&key(e)), Some(Callee::Builtin(_))) => root(fl, callee),
        _ => None,
    }
}

impl<'x, 'a, 'c, 'w> Fl<'x, 'a, 'c, 'w> {
    fn strand_item(&self) -> Option<usize> {
        self.cx.st.as_ref().map(|s| s.item)
    }

    /// 执行这些表达式可能改到的东西。
    pub fn changed_by<'e>(&self, es: impl IntoIterator<Item = &'e Expr>) -> Changes {
        Changes::exprs(self.cx.typed, self.cx.file, self.strand_item(), es)
    }

    pub fn changed_by_block(&self, b: &Block) -> Changes {
        Changes::block(self.cx.typed, self.cx.file, self.strand_item(), b)
    }

    /// 调用 `job` 可能改到的东西；`recv` 是它会修改的接收者。
    pub fn changed_by_call(&self, job: &Job, recv: Option<&Expr>) -> Changes {
        let mut c = Changes::default();
        let k = match job {
            Job::Item { file, item, .. } => Some(FnKey::Item { file: *file, item: *item }),
            Job::Member { idx } => self.cx.st.as_ref().map(|s| FnKey::Member { file: s.file, strand: s.item, member: *idx }),
            _ => None,
        };
        if let Some(k) = k {
            c.add_call(self.cx.typed, k);
        }
        if let Some(n) = recv.and_then(|r| root(self, r)) {
            c.names.insert(n.to_owned());
            c.in_place.insert(n.to_owned());
        }
        c
    }

    /// `e` 的值 `v` 还要用一阵，这期间会发生 `during`：值会不会跟着原来的位置变。
    pub fn risky(&mut self, v: V, e: &Expr, ty: &Ty, during: impl FnOnce(&Self) -> Changes) -> bool {
        let loose = match v.v {
            Val::Z => false,
            Val::M(_) => true,
            Val::S(_) => self.cx.tys.has_mut_heap(ty),
        };
        if !v.place || !loose {
            return false;
        }
        let c = during(self);
        match root(self, e) {
            // 局部的 `var` 只有写着它名字的代码能改；线的字段和 `var` 接收者，等待时别的调用也能改。
            Some(n) => c.names.contains(n) || (c.waits && self.lookup(n).is_none_or(|b| matches!(b.local, Local::Recv { .. }))),
            None => true,
        }
    }

    /// 给模式和迭代保留源。局部变量只换了整个值时，先抄下槽里的字节即可。
    /// 借用持续到绑定离开作用域，期间不得转移或回收原来的内容。
    pub fn binding_source(&mut self, v: V, e: &Expr, ty: &Ty, changes: Changes) -> (V, Option<String>) {
        if !v.place {
            return (v, None);
        }
        let name = root(self, e);
        let local = name.and_then(|n| self.lookup(n)).filter(|b| !matches!(b.local, Local::Recv { .. }));
        let replace = local.is_some() && name.is_some_and(|n| changes.names.contains(n) && !changes.in_place.contains(n));
        let mut val = v.v;
        if replace {
            if let Val::M(src) = val {
                let i = self.cx.tys.info(ty);
                let dst = self.b.slot(i.size(), i.align());
                self.b.memcpy(dst, src, i.size());
                val = Val::M(dst);
            }
        } else if self.risky(v, e, ty, |_| changes) {
            return (V::fresh(self.settle(v, ty)), None);
        }
        let loan = local.and_then(|b| b.loan).or_else(|| name.map(str::to_owned));
        (V::tmp(val), loan)
    }

    pub fn mark_loan(&mut self, loan: Option<String>) {
        if let Some(n) = loan {
            for b in self.scopes.last_mut().unwrap() {
                b.loan = Some(n.clone());
                b.unique = false;
                b.once = false;
            }
        }
    }

    pub fn borrowed(&self, name: &str) -> bool {
        self.scopes.iter().flatten().any(|b| b.loan.as_deref() == Some(name))
    }

    /// 同 [`Self::risky`]，会变时先留一份。
    pub fn steady(&mut self, v: V, e: &Expr, ty: &Ty, during: impl FnOnce(&Self) -> Changes) -> V {
        if self.risky(v, e, ty, during) {
            V::fresh(self.settle(v, ty))
        } else {
            v
        }
    }

    /// 按参数声明的次序求出参数。`call` 是调用本身可能改到的东西：求好的参数要一直用到调用结束。
    pub fn args(&mut self, args: &[Arg], params: &[(String, Ty)], call: &Changes) -> Vec<V> {
        let mut out = Vec::new();
        for (k, (_, pt)) in params.iter().enumerate() {
            let Some(a) = arg_for(args, params, k) else {
                out.push(self.dummy(pt));
                continue;
            };
            let v = self.expr_to(a, pt);
            out.push(self.steady(v, a, pt, |me| {
                let mut c = me.changed_by((k + 1..params.len()).filter_map(|i| arg_for(args, params, i)));
                c.extend(call);
                c
            }));
        }
        out
    }
}
