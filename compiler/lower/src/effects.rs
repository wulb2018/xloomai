//! 效应的降级：闭包（thunk、branch）、`do` / `undo`、`fire` / `compensate` / `after quiet`、`pay`、
//! `together`、`provide`、本线和模块里的 `act`、依赖接口的调用。

use std::collections::HashSet;

use x_sema::check::Signature;
use x_sema::ty::Ty;
use x_syntax::ast::{Arg, ArmBody, Block, Expr, ExprKind, Ident, Pattern, Pos, StmtKind, StrSeg};
use x_xir::{BinaryOp, ConvertOp, FuncKind, Host, IntCC, KeyRef, MType, Op, StepSpec, StepUse, Term, Value};

use crate::body::{Bind, Fl, Local, Own, TryMode, Val, V};
use crate::cx::Job;
use crate::expr::arg_for;
use crate::layout::{Repr, Shape};

// ---------------------------------------------------------------- 用到的名字

/// 表达式里出现的名字（不区分遮蔽，宁多勿少）。
pub fn names_expr(e: &Expr, out: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::Name(n) => {
            out.insert(n.clone());
        }
        ExprKind::Str(segs) => {
            for s in segs {
                if let StrSeg::Interp(x) = s {
                    names_expr(x, out);
                }
            }
        }
        ExprKind::Paren(x) | ExprKind::Do(x) | ExprKind::Reweave(x) | ExprKind::Unary { operand: x, .. } => names_expr(x, out),
        ExprKind::List(xs) => xs.iter().for_each(|x| names_expr(x, out)),
        ExprKind::Replace(deps) => deps.iter().for_each(|(_, x)| names_expr(x, out)),
        ExprKind::Plug(ops) => ops.iter().for_each(|(_, x)| names_expr(x, out)),
        ExprKind::Record { fields, .. } => fields.iter().for_each(|(_, x)| names_expr(x, out)),
        ExprKind::Lambda { body, .. } => names_expr(body, out),
        ExprKind::Match { scrutinee, arms } => {
            names_expr(scrutinee, out);
            for a in arms {
                names_pat(&a.pat, out);
                match &a.body {
                    ArmBody::Expr(x) => names_expr(x, out),
                    ArmBody::Block(b) => names_block(b, out),
                }
            }
        }
        ExprKind::Field { base, .. } => names_expr(base, out),
        ExprKind::Call { callee, args } => {
            names_expr(callee, out);
            args.iter().for_each(|a| names_expr(&a.value, out));
        }
        ExprKind::Index { base, args } => {
            names_expr(base, out);
            args.iter().for_each(|x| names_expr(x, out));
        }
        ExprKind::Try { inner, context } => {
            names_expr(inner, out);
            if let Some(c) = context {
                names_expr(c, out);
            }
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            names_expr(lhs, out);
            names_expr(rhs, out);
        }
        ExprKind::WaitField { field, old, within } => {
            names_expr(field, out);
            names_expr(old, out);
            within.iter().for_each(|x| names_expr(x, out));
        }
        ExprKind::Pay { call, within } => {
            names_expr(call, out);
            within.iter().for_each(|x| names_expr(x, out));
        }
        ExprKind::Fire { action, compensate } => {
            names_expr(action, out);
            compensate.iter().for_each(|x| names_expr(x, out));
        }
        ExprKind::Together(items) => items.iter().for_each(|(_, x)| names_expr(x, out)),
        ExprKind::TogetherFor { iter, limit, body, .. } => {
            names_expr(iter, out);
            if let Some(l) = limit {
                names_expr(l, out);
            }
            names_expr(body, out);
        }
        _ => {}
    }
}

fn names_pat(p: &Pattern, out: &mut HashSet<String>) {
    match p {
        Pattern::Lit(e) => names_expr(e, out),
        Pattern::Name { args: Some(xs), .. } => xs.iter().for_each(|x| names_pat(x, out)),
        _ => {}
    }
}

pub fn names_block(b: &Block, out: &mut HashSet<String>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Const(c) => {
                names_expr(&c.value, out);
                if let Some(e) = &c.else_ {
                    names_block(&e.body, out);
                }
            }
            StmtKind::Var { value, .. } => names_expr(value, out),
            StmtKind::Set { place, value } | StmtKind::RevAssign { place, value } => {
                names_expr(place, out);
                names_expr(value, out);
            }
            StmtKind::If { arms, else_ } => {
                for (c, b) in arms {
                    names_expr(c, out);
                    names_block(b, out);
                }
                if let Some(b) = else_ {
                    names_block(b, out);
                }
            }
            StmtKind::For { iter, body, .. } => {
                names_expr(iter, out);
                names_block(body, out);
            }
            StmtKind::While { cond, body } => {
                names_expr(cond, out);
                names_block(body, out);
            }
            StmtKind::Trial { body, otherwise } => {
                names_block(body, out);
                if let Some(o) = otherwise {
                    names_block(o, out);
                }
            }
            StmtKind::Hold(b) => names_block(b, out),
            StmtKind::Return(Some(e)) | StmtKind::Require(e) | StmtKind::Expect(e) | StmtKind::Wait(e) => names_expr(e, out),
            StmtKind::Fire { action, compensate, .. } => {
                names_expr(action, out);
                if let Some(c) = compensate {
                    names_expr(c, out);
                }
            }
            StmtKind::Draft(b) | StmtKind::Apply { body: b, .. } => names_block(b, out),
            StmtKind::During(d) => names_block(&d.body, out),
            StmtKind::Expr { expr, undo } => {
                names_expr(expr, out);
                if let Some(u) = undo {
                    names_expr(u, out);
                }
            }
            _ => {}
        }
    }
}

/// 闭包的环境：开头是几个 `ptr` 字段（第一个是主人），然后是捕获的名字。
pub struct EnvLayout {
    pub extras: Vec<u64>,
    pub caps: Vec<(Bind, u64)>,
    pub size: u64,
    pub align: u64,
}

impl<'x, 'a, 'c, 'w> Fl<'x, 'a, 'c, 'w> {
    /// 当前看得见的名字里，`names` 用到的那些（外层在前）。
    pub(crate) fn captures(&self, names: &HashSet<String>) -> Vec<Bind> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for sc in self.scopes.iter().rev() {
            for b in sc.iter().rev() {
                if names.contains(&b.name) && seen.insert(b.name.clone()) {
                    out.push(b.clone());
                }
            }
        }
        out.reverse();
        out
    }

    fn env_layout(&mut self, extras: usize, caps: Vec<Bind>) -> EnvLayout {
        let mut lays = vec![x_xir::xtype::Layout::new(8, 8); extras];
        for b in &caps {
            lays.push(self.cx.tys.info(&b.ty).lay);
        }
        let (offs, lay) = x_xir::xtype::record(&lays);
        EnvLayout {
            extras: offs[..extras].to_vec(),
            caps: caps.into_iter().zip(offs[extras..].iter().copied()).collect(),
            size: lay.size.max(8),
            align: lay.align.max(8),
        }
    }

    /// 生成一个闭包函数（`thunk` 或 `branch`），返回函数名和环境的地址。
    ///
    /// `deferred`：闭包会在这次调用结束以后才运行（撤销、补偿、静止时）。这时环境放在 `extras[0]` 名下
    /// （见 [`Fl::undo_owner`]），捕获的值深复制过去，闭包里新造的值用它自己那次调用的主人；否则环境放在栈上，捕获的值只是借用，
    /// 闭包里新造的值放在 `extras[0]` 这个主人名下。
    pub fn closure<F>(&mut self, kind: FuncKind, names: &HashSet<String>, extras: &[Value], deferred: bool, body: F) -> (String, Value)
    where
        F: for<'y> FnOnce(&mut Fl<'y, 'a, 'c, 'w>, Value, &[Value], &[u64]),
    {
        let caps = self.captures(names);
        let lay = self.env_layout(extras.len(), caps);
        let env = if deferred {
            self.b.alloc(extras[0], lay.size, lay.align)
        } else {
            self.b.slot(lay.size, lay.align)
        };
        for (v, off) in extras.iter().zip(&lay.extras) {
            self.b.store(*v, env, *off as i64);
        }
        for (b, off) in &lay.caps {
            let v = self.read_local(b);
            let dst = self.b.padd(env, *off as i64);
            if deferred {
                let src = self.to_mem(v.v, &b.ty);
                self.deep_copy(extras[0], dst, src, &b.ty);
            } else {
                self.store_val(dst, v.v, &b.ty);
            }
        }
        let name = format!("{}.k{}", self.b.name, self.cx.fresh_id());
        let (params, rets) = match kind {
            FuncKind::Branch => (vec![MType::Ptr, MType::I64], vec![MType::I32]),
            _ => (vec![MType::Ptr], vec![MType::I32]),
        };
        let caps: Vec<(Bind, u64)> = lay.caps;
        let extra_offs = lay.extras;
        self.sub_fn(&name, kind, params, rets, None, move |fl, ps| {
            let env = ps[0];
            if !deferred {
                let o = fl.b.load(MType::Ptr, env, extra_offs[0] as i64);
                fl.own = Own::V(o);
            }
            for (b, off) in &caps {
                let a = fl.b.padd(env, *off as i64);
                let v = fl.load_val(a, &b.ty);
                fl.bind(&b.name, Local::Val(v), b.ty.clone(), false);
            }
            body(fl, env, ps, &extra_offs);
        });
        (name, env)
    }

    // ------------------------------------------------------------ ? 在分支里

    /// 用 `?` 传出错误时，要交给外面的值的类型：所在函数的返回值，或者（草稿、提交里）原因的文字。
    pub fn carrier_ty(&self) -> Ty {
        match self.try_ {
            TryMode::Return | TryMode::Branch { report: false, .. } => self.ret_ty.clone(),
            TryMode::Report | TryMode::Branch { report: true, .. } => Ty::Str,
            TryMode::Forbidden => Ty::Unit,
        }
    }

    fn branch_mode(parent: TryMode, slot: Value) -> TryMode {
        match parent {
            TryMode::Return => TryMode::Branch { slot, report: false },
            TryMode::Branch { report, .. } => TryMode::Branch { slot, report },
            TryMode::Report => TryMode::Branch { slot, report: true },
            TryMode::Forbidden => TryMode::Forbidden,
        }
    }

    /// 分支传出的错误（放在 `addr`）：按所在函数的方式接着传出去。
    pub fn rethrow(&mut self, addr: Value, pos: Pos) {
        let ct = self.carrier_ty();
        let v = self.load_val(addr, &ct);
        if self.break_trial(v) {
            return;
        }
        match self.try_ {
            TryMode::Return => {
                self.emit_return(v, &ct, pos);
            }
            TryMode::Branch { slot, .. } => {
                let v = self.carry_out(v, &ct);
                self.store_val(slot, v, &ct);
                let one = self.branch_error();
                self.b.term_dead(Term::Return(vec![one]));
            }
            TryMode::Report => {
                let (p, n) = self.str_parts(Val::M(addr));
                self.b.op0(Op::Host(Host::Report { text: p, len: n }));
                self.b.term_dead(Term::Cancel);
            }
            TryMode::Forbidden => self.fail_text("together 的分支传出了错误"),
        }
    }

    /// `host.together` 的结果：`-1` 继续；`-2` 放弃这次调用；`k` 把分支 `k` 的错误传出去。
    fn after_together(&mut self, r: Value, errs: Value, cs: u64, pos: Pos) {
        let m1 = self.b.i64(-1);
        let ok = self.b.icmp(IntCC::Eq, r, m1);
        let okb = self.b.blk("together_ok");
        let not = self.b.blk("together_not_ok");
        self.b.brif(ok, okb, &[], not, &[]);
        self.b.switch_to(not);
        let m2 = self.b.i64(-2);
        let c = self.b.icmp(IntCC::Eq, r, m2);
        let cancel = self.b.blk("together_cancelled");
        let err = self.b.blk("together_err");
        self.b.brif(c, cancel, &[], err, &[]);
        self.b.switch_to(cancel);
        self.b.term_dead(Term::Cancel);
        self.b.switch_to(err);
        let csv = self.b.i64(i128::from(cs));
        let off = self.b.bin(BinaryOp::Imul, r, csv);
        let a = self.b.paddv(errs, off);
        self.rethrow(a, pos);
        self.b.switch_to(okb);
    }

    // ------------------------------------------------------------ together

    pub fn together(&mut self, items: &[(Ident, Expr)], ty: &Ty, pos: Pos) -> V {
        let st = self.cx.tys.strip(ty);
        let info = self.cx.tys.info(&st);
        let Shape::Record(fields) = info.shape.clone() else { return self.dummy(ty) };
        let res = self.b.slot(info.size().max(1), info.align());
        let ct = self.carrier_ty();
        let ci = self.cx.tys.info(&ct);
        let cs = crate::layout::up(ci.size().max(1), ci.align());
        let errs = self.b.slot(cs * items.len().max(1) as u64, ci.align());
        let owner = self.owner();
        let mut names = HashSet::new();
        for (_, x) in items {
            names_expr(x, &mut names);
        }
        let parent = self.try_;
        let items: Vec<(&Expr, Ty, u64)> = items
            .iter()
            .map(|(id, x)| {
                let f = fields.iter().find(|f| f.name == id.name);
                (x, f.map(|f| f.ty.clone()).unwrap_or(Ty::Unknown), f.map(|f| f.off).unwrap_or(0))
            })
            .collect();
        let n = items.len();
        let kind = self.branch_kind(items.iter().map(|(x, _, _)| *x));
        let (f, env) = self.closure(kind, &names, &[owner, res, errs], false, move |fl, env, ps, offs| {
            let idx = ps[1];
            let res = fl.b.load(MType::Ptr, env, offs[1] as i64);
            let errs = fl.b.load(MType::Ptr, env, offs[2] as i64);
            let csv = fl.b.i64(i128::from(cs));
            let off = fl.b.bin(BinaryOp::Imul, idx, csv);
            let slot = fl.b.paddv(errs, off);
            fl.try_ = Self::branch_mode_of(parent, slot);
            let end = fl.b.blk("branch_done");
            let mut cases = Vec::new();
            for k in 0..items.len() {
                cases.push((k as i128, fl.b.blk("item")));
            }
            fl.b.switch(idx, end, &cases);
            for ((x, t, o), (_, blk)) in items.iter().zip(cases) {
                fl.b.switch_to(blk);
                let v = fl.expr_to(x, t);
                let val = fl.settle(v, t);
                let a = fl.b.padd(res, *o as i64);
                fl.store_val(a, val, t);
                fl.b.jump(end, &[]);
            }
            fl.b.switch_to(end);
            let z = fl.b.i32(0);
            fl.b.ret(&[z]);
        });
        let fp = self.b.func_addr(&f);
        let count = self.b.i64(n as i128);
        let limit = self.b.i64(0);
        let r = self.together_op(count, limit, fp, env);
        self.after_together(r, errs, cs, pos);
        V::fresh(Val::M(res))
    }

    /// `together` 的分支：在 v0.2 的状态机里，分支会等待时编译成 `step branch`（xir.md 13.1），否则是普通的 `branch`。
    fn branch_kind<'e>(&self, items: impl Iterator<Item = &'e Expr>) -> FuncKind {
        let strand = self.cx.st.as_ref().map(|s| s.item);
        let file = self.cx.file;
        if self.stepping.is_some() && items.into_iter().any(|x| x_sema::waits::expr_waits(self.cx.typed, file, strand, x)) {
            FuncKind::StepWith(StepSpec { purpose: StepUse::Branch, frame: None })
        } else {
            FuncKind::Branch
        }
    }

    /// `host.together`。v0.2 的状态机里用等待格，并交给分支一份状态区的快照（xir.md 13.5）。
    fn together_op(&mut self, count: Value, limit: Value, func: Value, env: Value) -> Value {
        if self.stepping.is_none() {
            return self.b.host1(Host::Together { count, limit, func, env, wait: None });
        }
        let snap = self.snapshot();
        self.wait_host(-3, |cell| Host::Together { count, limit, func, env, wait: Some((snap, cell)) })
    }

    /// 状态区的快照：在临时主人名下复制一份，字段里堆上的部分深复制（分支读到的是块开始时的值，
    /// 不会和别的调用改字段冲突，xir.md 13.5）。没有状态区时是空地址。
    fn snapshot(&mut self) -> Value {
        let Some(st) = &self.cx.st else { return self.b.null() };
        let size = crate::layout::up(st.state_end, st.state_align);
        if size == 0 {
            return self.b.null();
        }
        let (align, mut fields): (u64, Vec<(u64, Ty)>) = (st.state_align, st.fields.values().cloned().collect());
        fields.sort_by_key(|(off, _)| *off);
        let own = self.b.host1(Host::OwnerCall);
        let snap = self.b.alloc(own, size, align);
        let s = self.b.host1(Host::State);
        self.b.memcpy(snap, s, size);
        for (off, t) in fields {
            if self.cx.tys.has_heap(&t) {
                let dst = self.b.padd(snap, off as i64);
                let src = self.b.padd(s, off as i64);
                self.deep_copy(own, dst, src, &t);
            }
        }
        snap
    }

    fn branch_mode_of(parent: TryMode, slot: Value) -> TryMode {
        Self::branch_mode(parent, slot)
    }

    pub fn together_for(&mut self, var: &Ident, iter: &Expr, limit: Option<&Expr>, body: &Expr, ty: &Ty, pos: Pos) -> V {
        let Ty::List(rt) = self.cx.tys.strip(ty) else { return self.dummy(ty) };
        let rt = (*rt).clone();
        let lt = self.ty_of(iter);
        let Ty::List(et) = self.cx.tys.strip(&lt) else { return self.dummy(ty) };
        let et = (*et).clone();
        let src = self.expr(iter);
        let Val::S(hdr) = src.v else { return self.dummy(ty) };
        let n = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
        let owner = self.owner();
        let ri = self.cx.tys.info(&rt);
        let rsz = self.b.i64(i128::from(ri.size()));
        let ral = self.b.i64(i128::from(ri.align()));
        let out = self.call_rt("x.rt.list_new", &[owner, n, rsz, ral], &[MType::Ptr])[0];
        let ct = self.carrier_ty();
        let ci = self.cx.tys.info(&ct);
        let cs = crate::layout::up(ci.size().max(1), ci.align());
        let one = self.b.i64(1);
        let n1 = self.b.bin(BinaryOp::Iadd, n, one);
        let csv = self.b.i64(i128::from(cs));
        let esz = self.b.bin(BinaryOp::Imul, n1, csv);
        let errs = self.b.allocv(owner, esz, ci.align());
        let lim = match limit {
            Some(l) => {
                let lt = self.ty_of(l);
                let v = self.expr(l);
                let Val::S(x) = v.v else { return self.dummy(ty) };
                let x = match self.cx.tys.strip(&lt) {
                    Ty::Int(k) if k.bits() < 64 => self.b.conv(if k.signed() { ConvertOp::Sext } else { ConvertOp::Uext }, MType::I64, x),
                    _ => x,
                };
                let z = self.b.i64(0);
                let pos_ok = self.b.icmp(IntCC::Sgt, x, z);
                let okb = self.b.blk("limit_ok");
                let bad = self.b.blk("limit_bad");
                self.b.brif(pos_ok, okb, &[], bad, &[]);
                self.b.switch_to(bad);
                self.fail_text("together for 的 limit 要是正数");
                self.b.switch_to(okb);
                x
            }
            None => self.b.i64(0),
        };
        let mut names = HashSet::new();
        names_expr(body, &mut names);
        let parent = self.try_;
        let es = self.size(&et);
        let rs = ri.size();
        let var = var.name.clone();
        let kind = self.branch_kind(std::iter::once(body));
        let (f, env) = self.closure(kind, &names, &[owner, out, errs, hdr], false, move |fl, env, ps, offs| {
            let idx = ps[1];
            let out = fl.b.load(MType::Ptr, env, offs[1] as i64);
            let errs = fl.b.load(MType::Ptr, env, offs[2] as i64);
            let src = fl.b.load(MType::Ptr, env, offs[3] as i64);
            let csv = fl.b.i64(i128::from(cs));
            let off = fl.b.bin(BinaryOp::Imul, idx, csv);
            let slot = fl.b.paddv(errs, off);
            fl.try_ = Self::branch_mode(parent, slot);
            let data = fl.b.load(MType::Ptr, src, 0);
            let esv = fl.b.i64(i128::from(es));
            let eo = fl.b.bin(BinaryOp::Imul, idx, esv);
            let ea = fl.b.paddv(data, eo);
            let ev = fl.load_val(ea, &et);
            fl.push();
            fl.bind(&var, Local::Val(ev), et.clone(), false);
            let v = fl.expr_to(body, &rt);
            let val = fl.owned(v, &rt);
            fl.pop();
            let od = fl.b.load(MType::Ptr, out, 0);
            let rsv = fl.b.i64(i128::from(rs));
            let ro = fl.b.bin(BinaryOp::Imul, idx, rsv);
            let da = fl.b.paddv(od, ro);
            fl.store_val(da, val, &rt);
            let z = fl.b.i32(0);
            fl.b.ret(&[z]);
        });
        let fp = self.b.func_addr(&f);
        let r = self.together_op(n, lim, fp, env);
        self.after_together(r, errs, cs, pos);
        V::fresh(Val::S(out))
    }

    // ------------------------------------------------------------ pay

    /// `x` 是负数时断线，否则原样返回。
    fn non_negative(&mut self, x: Value, why: &str) -> Value {
        let z = self.b.i64(0);
        let ok = self.b.icmp(IntCC::Sge, x, z);
        let okb = self.b.blk("budget_ok");
        let bad = self.b.blk("budget_bad");
        self.b.brif(ok, okb, &[], bad, &[]);
        self.b.switch_to(bad);
        self.fail_text(why);
        self.b.switch_to(okb);
        x
    }

    pub fn pay(&mut self, call: &Expr, within: &[Expr], ty: &Ty) -> V {
        let mut tokens = None;
        let mut nanos = None;
        for w in within {
            let t = self.ty_of(w);
            let v = self.expr(w);
            if let Val::S(x) = v.v {
                match self.cx.tys.strip(&t) {
                    Ty::Tokens => tokens = Some(x),
                    Ty::Duration => nanos = Some(x),
                    _ => {}
                }
            }
        }
        // 宿主用 -1 表示不限（xir.md 7.3），所以算出来是负数的预算在这里就断线，不能当成不限。
        let tokens = match tokens {
            Some(x) => self.non_negative(x, "pay 的 token 预算不能是负数"),
            None => self.b.i64(-1),
        };
        let nanos = match nanos {
            Some(x) => self.non_negative(x, "pay 的时间预算不能是负数"),
            None => self.b.i64(-1),
        };
        let ct = self.ty_of(call);
        let ci = self.cx.tys.info(&ct);
        let rslot = self.b.slot(ci.size().max(1), ci.align());
        let owner = self.owner();
        let mut names = HashSet::new();
        names_expr(call, &mut names);
        let (call_e, ct2) = (call, ct.clone());
        // v0.2 的状态机里，`pay` 的体也是状态机（xir.md 13.1），里面的调用停下时不占着工作线程。
        let kind = if self.stepping.is_some() { FuncKind::StepWith(StepSpec { purpose: StepUse::Body, frame: None }) } else { FuncKind::Thunk };
        let (f, env) = self.closure(kind, &names, &[owner, rslot], false, move |fl, env, _ps, offs| {
            let r = fl.b.load(MType::Ptr, env, offs[1] as i64);
            let v = fl.expr(call_e);
            let val = fl.settle(v, &ct2);
            fl.store_val(r, val, &ct2);
            let z = fl.b.i32(0);
            fl.b.ret(&[z]);
        });
        let fp = self.b.func_addr(&f);
        let r = if self.stepping.is_some() {
            self.wait_host(3, |cell| Host::Pay { tokens, nanos, func: fp, env, cell: Some(cell) })
        } else {
            self.b.host1(Host::Pay { tokens, nanos, func: fp, env, cell: None })
        };
        let ri = self.cx.tys.info(ty);
        let res = self.b.slot(ri.size(), ri.align());
        let p = self.payload_off(ty);
        let done = self.b.blk("paid");
        let over = self.b.blk("over_budget");
        let cancel = self.b.blk("pay_cancelled");
        let end = self.b.blk("pay_end");
        self.b.switch(r, cancel, &[(0, done), (1, over)]);
        self.b.switch_to(cancel);
        self.b.term_dead(Term::Cancel);
        self.b.switch_to(done);
        let v = self.load_val(rslot, &ct);
        match &ct {
            Ty::Res(..) => {
                let c = self.coerce(V::tmp(v), &ct, ty);
                self.store_val(res, c.v, ty);
            }
            _ => {
                let a = self.b.padd(res, p as i64);
                self.store_val(a, v, &ct);
            }
        }
        self.b.jump(end, &[]);
        self.b.switch_to(over);
        let one = self.b.i32(1);
        self.b.store(one, res, 0);
        if let Ty::Res(_, e) = ty {
            let e = (**e).clone();
            let ev = self.coerce(V::z(), &Ty::OverBudget, &e);
            let a = self.b.padd(res, p as i64);
            self.store_val(a, ev.v, &e);
        }
        self.b.jump(end, &[]);
        self.b.switch_to(end);
        V::fresh(Val::M(res))
    }

    // ------------------------------------------------------------ 撤销与补偿

    /// 以后才执行的闭包（撤销、补偿、`after quiet`）：v0.2 里 `e` 会等待时编译成 `step body`（xir.md 13.6），
    /// 宿主执行它时可以停下；否则是 `thunk`。
    fn deferred_kind(&self, e: &Expr) -> FuncKind {
        let strand = self.cx.st.as_ref().map(|s| s.item);
        if self.cx.v2 && x_sema::waits::expr_waits(self.cx.typed, self.cx.file, strand, e) {
            FuncKind::StepWith(StepSpec { purpose: StepUse::Body, frame: None })
        } else {
            FuncKind::Thunk
        }
    }

    /// 登记一个逆操作：撤销时运行 `e`（用到的名字各复制一份）。
    fn register_undo(&mut self, e: &Expr, after_quiet: bool) {
        let mut names = HashSet::new();
        names_expr(e, &mut names);
        let o = self.undo_owner();
        let kind = self.deferred_kind(e);
        let (f, env) = self.closure(kind, &names, &[o], true, move |fl, _env, _ps, _offs| {
            fl.expr(e);
            if fl.b.live() {
                let z = fl.b.i32(0);
                fl.b.ret(&[z]);
            }
        });
        let fp = self.b.func_addr(&f);
        if after_quiet {
            self.b.op0(Op::Host(Host::AfterQuiet { func: fp, env }));
        } else {
            self.b.op0(Op::Host(Host::Undo { func: fp, env }));
        }
    }

    /// `do 调用 undo 逆操作`。
    pub fn do_undo(&mut self, e: &Expr, u: &Expr) {
        match &e.kind {
            ExprKind::Do(inner) => self.expr(inner),
            _ => self.expr(e),
        };
        self.register_undo(u, false);
    }

    /// `fire 动作 compensate 补偿 [after quiet]`。
    pub fn fire(&mut self, action: &Expr, compensate: Option<&Expr>, after_quiet: bool, bind: Option<&Ident>, _pos: Pos) {
        if !after_quiet {
            let at = self.ty_of(action);
            let v = self.fire_value(action, compensate);
            // `const 名字 = fire ...`（types.md 8.1）。
            if let Some(b) = bind {
                if self.b.live() {
                    self.bind_const(&b.name, &at, v);
                }
            }
            return;
        }
        // 静止时才执行：动作和补偿的登记都放进一个 thunk。
        let mut names = HashSet::new();
        names_expr(action, &mut names);
        if let Some(c) = compensate {
            names_expr(c, &mut names);
        }
        let o = self.undo_owner();
        let (a, c) = (action, compensate);
        let kind = self.deferred_kind(action);
        let (f, env) = self.closure(kind, &names, &[o], true, move |fl, _env, _ps, _offs| {
            let at = fl.ty_of(a);
            let v = fl.expr(a);
            fl.compensate(v, &at, c);
            if fl.b.live() {
                let z = fl.b.i32(0);
                fl.b.ret(&[z]);
            }
        });
        let fp = self.b.func_addr(&f);
        self.b.op0(Op::Host(Host::AfterQuiet { func: fp, env }));
    }

    /// 执行动作，登记补偿，返回动作的结果。`together` 的一项直接用它的值。
    pub fn fire_value(&mut self, action: &Expr, compensate: Option<&Expr>) -> V {
        let at = self.ty_of(action);
        let v = self.expr(action);
        self.compensate(v, &at, compensate);
        v
    }

    fn compensate(&mut self, v: V, at: &Ty, c: Option<&Expr>) {
        let Some(c) = c else { return };
        if matches!(&c.kind, ExprKind::Name(n) if n == "none") {
            return;
        }
        self.push();
        self.bind_const("it", at, v);
        self.register_undo(c, false);
        self.pop();
    }

    // ------------------------------------------------------------ act

    /// 调用本线的 `act`：执行 forward，把 backward 登记为逆操作。
    pub fn do_member_act(&mut self, idx: usize, args: &[Arg], ty: &Ty) -> V {
        self.do_local_act(Job::Member { idx }, Job::MemberBwd { idx }, args, ty)
    }

    /// 调用模块里的 `act`。
    pub fn do_item_act(&mut self, file: usize, item: usize, targs: Vec<Ty>, args: &[Arg], ty: &Ty) -> V {
        self.do_local_act(Job::Item { file, item, targs: targs.clone() }, Job::ItemBwd { file, item, targs }, args, ty)
    }

    fn do_local_act(&mut self, fwd: Job, bwd: Job, args: &[Arg], _ty: &Ty) -> V {
        let (sig, _) = self.cx.job_sig(&fwd);
        let mut vals = Vec::new();
        for (k, (_, pt)) in sig.params.iter().enumerate() {
            let v = match arg_for(args, &sig.params, k) {
                Some(a) => self.expr_to(a, pt),
                None => self.dummy(pt),
            };
            let v = V { v: self.settle(v, pt), place: false, fresh: v.fresh };
            vals.push(v);
        }
        let (name, step) = self.want_callee(fwd);
        let r = self.call_local(&name, &sig, &[], &vals, step);
        // 逆操作的环境：forward 的参数和结果，各复制一份。
        let thunk = self.act_undo_thunk(bwd, &sig);
        let mut tys: Vec<Ty> = sig.params.iter().map(|(_, t)| t.clone()).collect();
        tys.push(sig.ret.clone());
        let lays: Vec<_> = tys.iter().map(|t| self.cx.tys.info(t).lay).collect();
        let (offs, lay) = x_xir::xtype::record(&lays);
        let o = self.undo_owner();
        let env = self.b.alloc(o, lay.size.max(8), lay.align.max(8));
        let all: Vec<Val> = vals.iter().map(|v| v.v).chain(std::iter::once(r.v)).collect();
        for ((v, t), off) in all.into_iter().zip(&tys).zip(&offs) {
            if self.repr(t) == Repr::Zero {
                continue;
            }
            let src = self.to_mem(v, t);
            let dst = self.b.padd(env, *off as i64);
            self.deep_copy(o, dst, src, t);
        }
        let fp = self.b.func_addr(&thunk);
        self.b.op0(Op::Host(Host::Undo { func: fp, env }));
        r
    }

    /// `act` 的逆操作 thunk：从环境里取出参数和结果，调用 backward。v0.2 里 backward 会等待时，
    /// 它是 `step body`，调用 backward 的 `step local` 版本（xir.md 13.6）。
    fn act_undo_thunk(&mut self, bwd: Job, sig: &Signature) -> String {
        let step = self.cx.may_wait(&bwd);
        let bwd = if step { bwd.stepped().expect("backward 有 step 版本") } else { bwd };
        let bname = self.cx.want(bwd);
        let name = format!("{bname}.undo");
        if !self.cx.helpers.insert(name.clone()) {
            return name;
        }
        let sig = sig.clone();
        let bn = bname.clone();
        let kind = if step { FuncKind::StepWith(StepSpec { purpose: StepUse::Body, frame: None }) } else { FuncKind::Thunk };
        self.sub_fn(&name, kind, vec![MType::Ptr], vec![MType::I32], None, move |fl, ps| {
            let env = ps[0];
            let mut tys: Vec<Ty> = sig.params.iter().map(|(_, t)| t.clone()).collect();
            tys.push(sig.ret.clone());
            let lays: Vec<_> = tys.iter().map(|t| fl.cx.tys.info(t).lay).collect();
            let (offs, _) = x_xir::xtype::record(&lays);
            let mut args = Vec::new();
            let mut params = Vec::new();
            for (t, off) in tys.iter().zip(&offs) {
                let a = fl.b.padd(env, *off as i64);
                match fl.repr(t) {
                    Repr::Zero => {}
                    Repr::Scalar(m) => {
                        args.push(fl.b.load(m, a, 0));
                        params.push(m);
                    }
                    Repr::Mem => {
                        args.push(a);
                        params.push(MType::Ptr);
                    }
                }
            }
            if step {
                fl.call_step(&bn, &args, &crate::expr::Abi { params, rets: Vec::new(), out: false });
            } else {
                fl.b.call(&bn, &args, &[]);
            }
            let z = fl.b.i32(0);
            fl.b.ret(&[z]);
        });
        name
    }

    /// 调用 `local` 函数：参数已经求好值。
    /// `step`：被调用的是 `step local` 函数（`want_callee` 的结果），按状态机的方式调用。
    pub fn call_local(&mut self, name: &str, sig: &Signature, recv: &[Value], vals: &[V], step: bool) -> V {
        let abi = self.abi(sig);
        let ret_heap = self.cx.tys.has_mut_heap(&sig.ret);
        let mut args = Vec::new();
        let out = if abi.out {
            let i = self.cx.tys.info(&sig.ret);
            let s = self.b.slot(i.size(), i.align());
            args.push(s);
            Some(s)
        } else {
            None
        };
        args.extend_from_slice(recv);
        for (v, (_, t)) in vals.iter().zip(&sig.params) {
            self.push_arg(*v, t, ret_heap, &mut args);
        }
        let rs = if step { self.call_step(name, &args, &abi) } else { self.b.call(name, &args, &abi.rets) };
        let r = match (out, rs.first()) {
            (Some(s), _) => Val::M(s),
            (None, Some(&x)) => Val::S(x),
            _ => Val::Z,
        };
        V::tmp(r)
    }

    // ------------------------------------------------------------ 依赖接口

    fn arg_value(&mut self, args: &[Arg], sig: &Signature, i: usize) -> V {
        let t = &sig.params[i].1;
        match arg_for(args, &sig.params, i) {
            Some(a) => self.expr_to(a, t),
            None => self.dummy(t),
        }
    }

    /// 经宿主调用依赖接口的成员：`fn` 用 `host.call`，`act` 用 `host.act`（宿主登记 backward）。
    /// `one`：`many` 的依赖里的哪一根，是循环变量的名字；这时用 `host.many_call`。
    pub fn call_iface(&mut self, k: &str, one: Option<&str>, iface: &x_sema::ty::TypeId, name: &str, args: &[Arg], ty: &Ty) -> V {
        let members = self.cx.tys.q.iface_members(iface);
        let Some((_, sig)) = members.into_iter().find(|(n, _)| n == name) else { return self.dummy(ty) };
        let (size, align, offs) = self.arg_record(&sig.params);
        let ri = self.cx.tys.info(&sig.ret);
        let act = sig.act;
        // act 的参数记录和返回槽要一直有效到撤销完或者作废。先求好全部参数：里面可能也有 act。
        let mut early = Vec::new();
        if act {
            for (i, (_, pt)) in sig.params.iter().enumerate() {
                let v = self.arg_value(args, &sig, i);
                early.push(V { v: self.settle(v, pt), place: false, fresh: v.fresh });
            }
        }
        let (rec, ret, o) = if act {
            let o = self.undo_owner();
            let rec = self.b.alloc(o, size.max(1), align);
            let ret = self.b.alloc(o, ri.size().max(1), ri.align());
            (rec, ret, Some(o))
        } else {
            let rec = self.b.slot(size.max(1), align);
            let ret = if ri.size() == 0 { self.b.null() } else { self.b.slot(ri.size(), ri.align()) };
            (rec, ret, None)
        };
        for (i, (_, pt)) in sig.params.iter().enumerate() {
            let v = match early.get(i) {
                Some(v) => *v,
                None => self.arg_value(args, &sig, i),
            };
            let a = self.b.padd(rec, offs[i] as i64);
            match o {
                Some(o) if self.cx.tys.has_heap(pt) => {
                    let src = self.to_mem(v.v, pt);
                    self.deep_copy(o, a, src, pt);
                }
                _ => self.store_val(a, v.v, pt),
            }
        }
        let target = KeyRef { key: k.to_string(), name: name.to_string(), pos: x_xir::Pos::default() };
        if act {
            if let Some(st) = &mut self.cx.st {
                st.acts.insert((k.to_string(), name.to_string()));
            }
        }
        let who = one.map(|n| match self.lookup(n) {
            Some(b) => match self.read_local(&b).v {
                Val::S(x) => x,
                _ => self.b.i64(0),
            },
            None => self.b.i64(0),
        });
        let r = if let Some(who) = who {
            if self.stepping.is_some() {
                self.wait_host(3, |cell| Host::ManyCall { target, who, args: rec, ret, cell: Some(cell) })
            } else {
                self.b.host1(Host::ManyCall { target, who, args: rec, ret, cell: None })
            }
        } else if self.stepping.is_some() {
            // v0.2 的状态机：用等待格，还没好就停下（xir.md 13.4）。
            self.wait_host(3, |cell| {
                if act {
                    Host::Act { target, args: rec, ret, cell: Some(cell) }
                } else {
                    Host::Call { target, args: rec, ret, cell: Some(cell) }
                }
            })
        } else if act {
            self.b.host1(Host::Act { target, args: rec, ret, cell: None })
        } else {
            self.b.host1(Host::Call { target, args: rec, ret, cell: None })
        };
        self.b.cancel_unless_zero(r);
        // 别的线交来的值：在自己的主人名下留一份。v0.2 里大多已经是了，常量还在它的镜像里。
        let v = self.load_val(ret, &sig.ret);
        let v = match self.cx.tys.has_heap(&sig.ret) {
            true if self.cx.v2 => {
                let o = self.owner();
                self.keep_val(o, v, &sig.ret)
            }
            true => self.clone_val(v, &sig.ret),
            false => v,
        };
        V::fresh(v)
    }

    // ------------------------------------------------------------ provide

    /// `provide 键 = self`：按接口的 ABI 结构（spec/xir.md 5.2）填好，交给宿主。
    pub fn provide(&mut self, key: &Ident, _value: &Expr) {
        let Some(st) = &self.cx.st else { return };
        let Some(Ty::Iface(iid)) = st.gives.get(&key.name).cloned() else { return };
        let callables = st.callables.clone();
        let members = self.cx.tys.q.iface_members(&iid);
        let count = 1 + members.iter().map(|(_, s)| if s.act { 2 } else { 1 }).sum::<usize>();
        let o = self.b.host1(Host::OwnerStrand);
        let v = self.b.alloc(o, 8 * count as u64, 8);
        let s = self.b.host1(Host::State);
        self.b.store(s, v, 0);
        let mut off = 8;
        for (name, sig) in members {
            let Some(&idx) = callables.get(&name) else {
                off += if sig.act { 16 } else { 8 };
                continue;
            };
            let f = self.cx.want(Job::Entry { idx });
            let fp = self.b.func_addr(&f);
            self.b.store(fp, v, off);
            off += 8;
            if sig.act {
                let g = self.cx.want(Job::EntryBwd { idx });
                let gp = self.b.func_addr(&g);
                self.b.store(gp, v, off);
                off += 8;
            }
        }
        self.b.op0(Op::Host(Host::Provide { key: key.name.clone(), value: v }));
    }
}
