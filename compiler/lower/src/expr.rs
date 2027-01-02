//! 表达式的降级：字面量、名字、字段、运算、调用、内置方法、预置函数、字符串插值。

use x_sema::check::Signature;
use x_sema::ty::{FloatK, IntK, Ty};
use x_sema::typed::{key, Callee, Ref};
use x_sema::waits::Changes;
use x_syntax::ast::{Arg, BinOp, Expr, ExprKind, Ident, Pos, StrSeg, Type, TypeTerm, UnOp};
use x_xir::{BinaryOp, ConvertOp, FloatCC, Host, IntCC, KeyRef, MType, Op, Term, UnaryOp, Value};

use crate::body::{Fl, Own, PlaceV, Val, V};
use crate::cx::Job;
use crate::layout::{Repr, Shape};
use crate::limits::place_text;
use crate::tools::{arg_of, refine_of};

/// 只保留下标的值，不提前取元素的地址。
#[derive(Clone, Copy)]
pub enum At {
    Item(Value),
    Key(V),
}

/// 整数字面量的值（可以带 `_`、`0x`、`0b`、`0o`）。
pub fn parse_int(s: &str) -> Option<i128> {
    let t: String = s.chars().filter(|c| *c != '_').collect();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()?
    } else if let Some(b) = t.strip_prefix("0b") {
        i128::from_str_radix(b, 2).ok()?
    } else if let Some(o) = t.strip_prefix("0o") {
        i128::from_str_radix(o, 8).ok()?
    } else {
        t.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// 同一种数字相加：整数溢出时断线。
fn add_op(st: &Ty) -> BinaryOp {
    match st {
        Ty::Float(_) => BinaryOp::Fadd,
        Ty::Int(k) if !k.signed() => BinaryOp::IaddU,
        _ => BinaryOp::IaddS,
    }
}

/// 按名字（或唯一一个不写名字的参数）找到第 `i` 个参数的表达式。
pub fn arg_for<'e>(args: &'e [Arg], params: &[(String, Ty)], i: usize) -> Option<&'e Expr> {
    let pn = &params.get(i)?.0;
    if let Some(a) = args.iter().find(|a| a.name.as_ref().is_some_and(|n| &n.name == pn)) {
        return Some(&a.value);
    }
    if params.len() == 1 && args.len() == 1 && args[0].name.is_none() {
        return Some(&args[0].value);
    }
    None
}

/// 函数在 XIR 里的签名：返回值在内存里时，调用方先传一个写结果的地址。
pub struct Abi {
    pub params: Vec<MType>,
    pub rets: Vec<MType>,
    /// 返回值写进第一个参数指向的内存。
    pub out: bool,
}

/// 签名对应的 XIR 签名。`var` 接收者传位置的地址和它的主人。
pub fn abi_of(tys: &mut crate::layout::Types, sig: &Signature) -> Abi {
    let mut params = Vec::new();
    let mut rets = Vec::new();
    let mut out = false;
    match tys.repr(&sig.ret) {
        Repr::Mem => {
            out = true;
            params.push(MType::Ptr);
        }
        Repr::Scalar(t) => rets.push(t),
        Repr::Zero => {}
    }
    if let Some(r) = &sig.recv {
        if sig.recv_mut {
            params.push(MType::Ptr);
            params.push(MType::Ptr);
        } else {
            param_mtype(tys, r, &mut params);
        }
    }
    for (_, t) in &sig.params {
        param_mtype(tys, t, &mut params);
    }
    Abi { params, rets, out }
}

/// 一个参数在 XIR 里的类型：内存里的值传地址，大小为 0 的值不传。
pub fn param_mtype(tys: &mut crate::layout::Types, t: &Ty, out: &mut Vec<MType>) {
    match tys.repr(t) {
        Repr::Mem => out.push(MType::Ptr),
        Repr::Scalar(m) => out.push(m),
        Repr::Zero => {}
    }
}

impl<'x, 'a, 'c, 'w> Fl<'x, 'a, 'c, 'w> {
    pub fn abi(&mut self, sig: &Signature) -> Abi {
        abi_of(&mut self.cx.tys, sig)
    }

    /// 降级表达式，并转换成需要的类型（错误并集等）。
    pub fn expr_to(&mut self, e: &Expr, to: &Ty) -> V {
        let from = self.ty_of(e);
        let v = self.expr(e);
        self.coerce(v, &from, to)
    }

    /// 只提前选主人，不提前求位置。线的字段和可变接收者要等到提交时才分配。
    pub fn outer_local(&self, e: &Expr) -> Option<crate::body::Bind> {
        if self.rounds.is_empty() {
            return None;
        }
        let b = self.lookup(crate::steady::root(self, e)?)?;
        (b.mutable && b.level < self.rounds.len() && !matches!(b.local, crate::body::Local::Recv { .. })).then_some(b)
    }

    pub fn towards(&mut self, dest: Option<Own>, e: &Expr, ty: &Ty) -> V {
        match dest {
            Some(own) => V::fresh(self.value_in(own, e, ty)),
            None => self.expr_to(e, ty),
        }
    }

    /// 构造位置直接用目标主人。普通调用、转换仍在当前主人下求值，再带出去。
    fn value_in(&mut self, own: Own, e: &Expr, ty: &Ty) -> Val {
        let dest = Some(own);
        if self.cx.tys.has_heap(ty) && self.ty_of(e) == *ty && self.want_of(e).is_none_or(|w| w == *ty) {
            let was = self.mark(e.pos);
            let v = match &e.kind {
                ExprKind::Name(n) if self.passing.as_ref().is_some_and(|(name, o, _)| name == n && *o == own) => {
                    let flag = self.passing.as_ref().unwrap().2.clone();
                    self.set_flag(&flag, true);
                    Some(self.name(e, n, ty).v)
                }
                ExprKind::Paren(x) => Some(self.value_in(own, x, ty)),
                ExprKind::List(xs) => Some(self.list_lit(xs, ty, dest).v),
                ExprKind::Record { fields, rest, .. } => Some(self.record_lit(fields, rest.as_deref(), ty, dest).v),
                ExprKind::If { arms, else_ } => Some(self.if_value(arms, else_, ty, dest).v),
                ExprKind::Match { scrutinee, arms } => Some(self.match_(scrutinee, arms, Some(ty), dest).v),
                ExprKind::Call { .. } => match self.cx.typed.calls.get(&key(e)) {
                    Some(Callee::Variant { .. } | Callee::Distinct(_)) => Some(self.call(e, ty, dest).v),
                    Some(Callee::Prelude(n)) if matches!(n.as_str(), "some" | "ok" | "err" | "copy") =>
                        Some(self.call(e, ty, dest).v),
                    _ => None,
                },
                _ => None,
            };
            self.b.at = was;
            if let Some(v) = v {
                return v;
            }
        }
        let v = self.expr_to(e, ty);
        self.placed(own, v, ty)
    }

    pub fn expr(&mut self, e: &Expr) -> V {
        let ty = self.ty_of(e);
        let was = self.mark(e.pos);
        let mut v = self.expr_inner(e, &ty);
        if let Some(w) = self.want_of(e) {
            if !matches!(ty, Ty::Never) {
                v = self.coerce(v, &ty, &w);
            }
        }
        self.b.at = was;
        v
    }

    fn expr_inner(&mut self, e: &Expr, ty: &Ty) -> V {
        match &e.kind {
            ExprKind::Weave { key, .. } => self.weave_expr(e, key.as_ref(), ty),
            ExprKind::Int(s) => {
                let v = parse_int(s).unwrap_or(0);
                self.number(v, ty)
            }
            ExprKind::Float(s) => {
                let t: String = s.chars().filter(|c| *c != '_').collect();
                let x: f64 = t.parse().unwrap_or(0.0);
                match self.repr(ty) {
                    Repr::Scalar(m) if m.is_float() => V::fresh(Val::S(self.b.fconst(m, x))),
                    Repr::Scalar(m) => V::fresh(Val::S(self.b.iconst(m, x as i128))),
                    _ => V::z(),
                }
            }
            ExprKind::Qty { num, unit } => {
                // 太大的在检查时已经报过。
                let v = x_sema::check::qty(num, unit).unwrap_or(0);
                V::fresh(Val::S(self.b.i64(v.into())))
            }
            ExprKind::Str(segs) => self.string(segs),
            ExprKind::Char(c) => V::fresh(Val::S(self.b.i32(*c as i128))),
            ExprKind::Bool(b) => V::fresh(Val::S(self.b.i8(i128::from(*b)))),
            ExprKind::SelfRef => V::z(),
            ExprKind::Name(n) => self.name(e, n, ty),
            ExprKind::Paren(x) => self.expr(x),
            ExprKind::List(xs) => self.list_lit(xs, ty, None),
            ExprKind::Record { fields, rest, .. } => self.record_lit(fields, rest.as_deref(), ty, None),
            ExprKind::Lambda { .. } => self.unsupported(e.pos, "a lambda can only be passed to a built-in method of a list", ty),
            ExprKind::If { arms, else_ } => self.if_value(arms, else_, ty, None),
            ExprKind::Match { scrutinee, arms } => {
                let r = ty.clone();
                self.match_(scrutinee, arms, Some(&r), None)
            }
            ExprKind::Field { base, name } => self.field(e, base, &name.name, ty),
            ExprKind::Call { .. } => self.call(e, ty, None),
            ExprKind::Index { base, args } => self.index(e, base, args, ty),
            ExprKind::Try { inner, context } => {
                if let Some(c) = context {
                    // 说明附在错误上（v0.1 的 XIR 还没有放说明的地方，先求值，不使用）。
                    self.expr(c);
                }
                self.try_(inner, e.pos)
            }
            ExprKind::Unit => V::z(),
            ExprKind::Reweave(path) => self.reweave_self(path, ty),
            ExprKind::Replace(deps) => {
                let keys = deps.iter().map(|(k, _)| k.name.clone()).collect();
                self.reweave_now(deps.iter().map(|(_, x)| x), e.pos, ty, |paths, out, cell| Host::Replace { keys, paths, out, cell })
            }
            ExprKind::Plug(ops) => {
                let kinds = ops.iter().map(|(op, _)| *op == x_syntax::ast::PlugOp::Insert).collect();
                self.reweave_now(ops.iter().map(|(_, x)| x), e.pos, ty, |texts, out, cell| Host::Plug { inserts: kinds, texts, out, cell })
            }
            ExprKind::Unary { op, operand } => self.unary(*op, operand, ty),
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs, ty, e.pos),
            ExprKind::Do(x) => self.expr(x),
            ExprKind::Pay { call, within } => self.pay(call, within, ty),
            ExprKind::Fire { action, compensate } => self.fire_value(action, compensate.as_deref()),
            ExprKind::WaitField { field, old, within } => self.wait_field(field, old, within.as_deref(), ty),
            ExprKind::Together(items) => self.together(items, ty, e.pos),
            ExprKind::TogetherFor { var, iter, limit, body } => self.together_for(var, iter, limit.as_deref(), body, ty, e.pos),
        }
    }

    fn number(&mut self, v: i128, ty: &Ty) -> V {
        match self.repr(ty) {
            Repr::Scalar(m) if m.is_float() => V::fresh(Val::S(self.b.fconst(m, v as f64))),
            Repr::Scalar(m) => V::fresh(Val::S(self.b.iconst(m, v))),
            _ => V::z(),
        }
    }

    // ------------------------------------------------------------ 名字与字段

    fn name(&mut self, e: &Expr, n: &str, ty: &Ty) -> V {
        if let Some(b) = self.lookup(n) {
            let v = self.read_local(&b);
            // 以后不再用这个名字：内容直接交出去（moves.rs）。
            let last = b.once || self.moving.contains(n);
            return if last { V::fresh(v.v) } else { v };
        }
        match self.cx.typed.refs.get(&key(e)).cloned() {
            Some(Ref::Member(m)) => self.member_value(&m, e.pos, ty),
            Some(Ref::Const { file, item }) => self.module_const(file, item, ty),
            Some(Ref::None) => {
                let i = self.cx.tys.info(ty);
                V::fresh(Val::M(self.b.slot(i.size(), i.align())))
            }
            Some(Ref::Variant { name, .. }) => self.unit_variant(&name, ty),
            None => self.unsupported(e.pos, &format!("name `{n}`"), ty),
        }
    }

    /// 线的成员当作值：字段、常量；依赖句柄没有值。
    fn member_value(&mut self, m: &str, pos: Pos, ty: &Ty) -> V {
        let Some(st) = &self.cx.st else { return self.unsupported(pos, "a member of a strand used outside it", ty) };
        if let Some((off, fty)) = st.fields.get(m).cloned() {
            let s = self.b.host1(Host::State);
            let a = self.b.padd(s, off as i64);
            let v = self.load_val(a, &fty);
            return V { v, place: true, fresh: false };
        }
        if let Some(c) = st.consts.get(m).copied() {
            let file = st.file;
            let saved = std::mem::replace(&mut self.cx.file, file);
            let v = self.expr_to(&c.value, ty);
            self.cx.file = saved;
            return v;
        }
        V::z()
    }

    /// 模块的常量：每次用到时求它的值（常量的值是字面量这样的简单表达式）。
    fn module_const(&mut self, file: usize, item: usize, ty: &Ty) -> V {
        let w = self.cx.w;
        let Some(ast) = &w.files[file].ast else { return V::z() };
        let x_syntax::ast::ItemKind::Const(c) = &ast.items[item].kind else { return V::z() };
        self.declared_value(file, Default::default(), &c.value, ty)
    }

    /// 模块常量和字段默认值都在声明的模块里求值，看不到调用处的局部名字。
    fn declared_value(&mut self, file: usize, subst: std::collections::HashMap<String, Ty>, x: &Expr, ty: &Ty) -> V {
        let file = std::mem::replace(&mut self.cx.file, file);
        let saved = std::mem::replace(&mut self.subst, subst);
        let scopes = std::mem::replace(&mut self.scopes, vec![Vec::new()]);
        let v = self.expr_to(x, ty);
        self.scopes = scopes;
        self.subst = saved;
        self.cx.file = file;
        v
    }

    /// 不带数据的分支：`Direction.east`。
    fn unit_variant(&mut self, name: &str, ty: &Ty) -> V {
        let Some(i) = self.cx.tys.variant_index(ty, name) else { return V::z() };
        V::fresh(self.make_tagged(ty, i as i128, &[]))
    }

    /// 表达式是不是一个可修改的位置（或它的一部分）：可修改的局部名字、线的字段，以及它们的字段、下标。
    pub fn is_place(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Name(n) => match self.lookup(n) {
                Some(b) => (b.mutable || b.loan.is_some()) && !self.moving.contains(n),
                None => matches!(self.cx.typed.refs.get(&key(e)), Some(Ref::Member(m)) if self.cx.st.as_ref().is_some_and(|s| s.fields.contains_key(m))),
            },
            ExprKind::Field { base, name } => {
                if matches!(base.kind, ExprKind::SelfRef) {
                    return self.cx.st.as_ref().is_some_and(|s| s.fields.contains_key(&name.name));
                }
                !self.cx.typed.refs.contains_key(&key(e)) && self.is_place(base) && !matches!(self.ty_of(base), Ty::Membrane(_))
            }
            // `Bytes` 的内容不可变，只能读。
            ExprKind::Index { base, .. } => self.is_place(base) && self.ty_of(base) != Ty::Bytes,
            ExprKind::Paren(x) => self.is_place(x),
            _ => false,
        }
    }

    /// 可修改的位置的地址和主人。
    pub fn place(&mut self, e: &Expr) -> Option<PlaceV> {
        let at = self.indexes(e);
        self.place_at(e, &mut at.into_iter())
    }

    /// 先求出位置里的各个下标，从左到右。下标里的调用可能让前面的列表换了存放的地方，所以全部求完再算地址（[`Self::place_at`]）。
    pub fn indexes(&mut self, e: &Expr) -> Vec<At> {
        let mut out = Vec::new();
        if self.is_place(e) {
            self.push_indexes(e, &mut out);
        }
        out
    }

    fn push_indexes(&mut self, e: &Expr, out: &mut Vec<At>) {
        match &e.kind {
            ExprKind::Field { base, .. } if !matches!(base.kind, ExprKind::SelfRef) => self.push_indexes(base, out),
            ExprKind::Paren(x) => self.push_indexes(x, out),
            ExprKind::Index { base, args } => {
                self.push_indexes(base, out);
                let Some(a) = args.first() else { return };
                if let Ty::Map(k, _) = self.cx.tys.strip(&self.ty_of(base)) {
                    // 后续下标、参数甚至回调都可能改掉键所在的位置。
                    let x = self.expr_to(a, &k);
                    out.push(At::Key(V::tmp(self.settle(x, &k))));
                } else if let Val::S(i) = self.expr(a).v {
                    out.push(At::Item(i));
                }
            }
            _ => {}
        }
    }

    /// 位置的地址；`at` 是 [`Self::indexes`] 求好的下标。
    pub fn place_at(&mut self, e: &Expr, at: &mut std::vec::IntoIter<At>) -> Option<PlaceV> {
        match &e.kind {
            ExprKind::Name(n) => {
                if let Some(b) = self.lookup(n) {
                    if !b.mutable {
                        return None;
                    }
                    let addr = self.local_addr(&b.local)?;
                    return Some(match b.local {
                        crate::body::Local::Recv { owner, .. } => PlaceV { addr, own: Own::V(owner) },
                        _ => PlaceV { addr, own: self.level_own(b.level) },
                    });
                }
                match self.cx.typed.refs.get(&key(e)) {
                    Some(Ref::Member(m)) => {
                        let m = m.clone();
                        self.field_place(&m)
                    }
                    _ => None,
                }
            }
            ExprKind::Field { base, name } => {
                if matches!(base.kind, ExprKind::SelfRef) {
                    return self.field_place(&name.name);
                }
                let bt = self.ty_of(base);
                let p = self.place_at(base, at)?;
                let st = self.cx.tys.strip(&bt);
                match &self.cx.tys.info(&st).shape {
                    Shape::Record(fs) => {
                        let f = fs.iter().find(|f| f.name == name.name)?;
                        let addr = self.part_addr(p.addr, f.offset(), f.boxed);
                        Some(PlaceV { addr, ..p })
                    }
                    // 区分类型的 `.value`：布局相同。
                    _ => Some(p),
                }
            }
            ExprKind::Index { base, .. } => {
                let bt = self.ty_of(base);
                let p = self.place_at(base, at)?;
                let hdr = self.b.load(MType::Ptr, p.addr, 0);
                let addr = match (self.cx.tys.strip(&bt), at.next()?) {
                    (Ty::List(et), At::Item(i)) => {
                        let es = self.size(&et);
                        let esv = self.b.i64(i128::from(es));
                        self.call_rt("x.rt.list_at", &[hdr, i, esv], &[MType::Ptr])[0]
                    }
                    (Ty::Map(k, v), At::Key(key)) => self.map_at(hdr, key, &k, &v, e.pos),
                    _ => return None,
                };
                Some(PlaceV { addr, ..p })
            }
            ExprKind::Paren(x) => self.place_at(x, at),
            _ => None,
        }
    }

    pub fn field_place(&mut self, m: &str) -> Option<PlaceV> {
        let (off, _) = self.cx.st.as_ref()?.fields.get(m).cloned()?;
        let s = self.b.host1(Host::State);
        let addr = self.b.padd(s, off as i64);
        Some(PlaceV { addr, own: Own::Strand })
    }

    fn field(&mut self, e: &Expr, base: &Expr, name: &str, ty: &Ty) -> V {
        match self.cx.typed.refs.get(&key(e)).cloned() {
            Some(Ref::Const { file, item }) => return self.module_const(file, item, ty),
            Some(Ref::Variant { name, .. }) => return self.unit_variant(&name, ty),
            _ => {}
        }
        if matches!(base.kind, ExprKind::SelfRef) {
            return self.member_value(name, e.pos, ty);
        }
        let bt = self.ty_of(base);
        if let Ty::Membrane(_) = bt {
            let ExprKind::Name(k) = &base.kind else { return self.unsupported(e.pos, "a membrane field must be read through its dependency key", ty) };
            let i = self.cx.tys.info(ty);
            let dst = self.b.slot(i.size(), i.align());
            let target = KeyRef { key: k.clone(), name: name.to_string(), pos: x_xir::Pos::default() };
            self.b.op0(Op::Host(Host::FieldRead { target, dst }));
            let v = self.load_val(dst, ty);
            return V::fresh(v);
        }
        if self.is_place(e) {
            if let Some(p) = self.place(e) {
                let v = self.load_val(p.addr, ty);
                return V { v, place: true, fresh: false };
            }
        }
        let bv = self.expr(base);
        let st = self.cx.tys.strip(&bt);
        match self.cx.tys.info(&st).shape.clone() {
            Shape::Record(fs) => {
                let Some(f) = fs.iter().find(|f| f.name == name) else { return self.dummy(ty) };
                let Val::M(a) = bv.v else { return self.dummy(ty) };
                let fa = self.part_addr(a, f.offset(), f.boxed);
                let v = self.load_val(fa, ty);
                V { v, place: bv.place, fresh: bv.fresh }
            }
            // 区分类型的 `.value`。
            _ => bv,
        }
    }

    fn index(&mut self, e: &Expr, base: &Expr, args: &[Expr], ty: &Ty) -> V {
        if self.is_place(e) {
            if let Some(p) = self.place(e) {
                let v = self.load_val(p.addr, ty);
                return V { v, place: true, fresh: false };
            }
        }
        let bv = self.expr(base);
        let Some(ix) = args.first() else { return self.dummy(ty) };
        if self.cx.tys.strip(&self.ty_of(base)) == Ty::Bytes {
            // 临时做一个列表头，越界的检查和列表用同一个。
            let (p, l) = self.str_parts(bv.v);
            let Val::S(i) = self.expr(ix).v else { return self.dummy(ty) };
            let hdr = self.b.slot(24, 8);
            self.b.store(p, hdr, 0);
            self.b.store(l, hdr, 8);
            let one = self.b.i64(1);
            let a = self.call_rt("x.rt.list_at", &[hdr, i, one], &[MType::Ptr])[0];
            return V::fresh(self.load_val(a, ty));
        }
        let Val::S(hdr) = bv.v else { return self.dummy(ty) };
        if let Ty::Map(k, v) = self.cx.tys.strip(&self.ty_of(base)) {
            let key = self.expr_to(ix, &k);
            let addr = self.map_at(hdr, key, &k, &v, e.pos);
            return V { v: self.load_val(addr, ty), ..bv };
        }
        let Val::S(i) = self.expr(ix).v else { return self.dummy(ty) };
        let es = self.size(ty);
        let esv = self.b.i64(i128::from(es));
        let a = self.call_rt("x.rt.list_at", &[hdr, i, esv], &[MType::Ptr])[0];
        let v = self.load_val(a, ty);
        V { v, place: bv.place, fresh: bv.fresh }
    }

    // ------------------------------------------------------------ 字面量：列表、记录、字符串

    fn list_lit(&mut self, xs: &[Expr], ty: &Ty, dest: Option<Own>) -> V {
        self.new_list(xs.len(), ty, dest, |fl, k, et| fl.towards(dest, &xs[k], et))
    }

    fn new_list(&mut self, len: usize, ty: &Ty, dest: Option<Own>, mut item: impl FnMut(&mut Self, usize, &Ty) -> V) -> V {
        let Ty::List(et) = self.cx.tys.strip(ty) else { return V::z() };
        let et = (*et).clone();
        if len == 0 {
            return V::fresh(Val::S(self.b.null()));
        }
        let i = self.cx.tys.info(&et);
        let owner = self.own_value(dest.unwrap_or(self.own));
        let n = self.b.i64(len as i128);
        let sz = self.b.i64(i128::from(i.size()));
        let al = self.b.i64(i128::from(i.align()));
        let hdr = self.call_rt("x.rt.list_new", &[owner, n, sz, al], &[MType::Ptr])[0];
        for k in 0..len {
            let v = item(self, k, &et);
            let val = self.owned(v, &et);
            let data = self.b.load(MType::Ptr, hdr, 0);
            let a = self.b.padd(data, (k as u64 * i.size()) as i64);
            self.store_val(a, val, &et);
        }
        V::fresh(Val::S(hdr))
    }

    pub fn field_default(&mut self, record: &Ty, i: usize, ty: &Ty) -> Option<V> {
        let Ty::Adt(id, args) = record else { return None };
        let d = self.cx.tys.q.def(id.m, &id.name)?;
        let x_syntax::ast::ItemKind::Record(r) = self.cx.tys.q.item(&d) else { return None };
        let x = r.fields.get(i)?.default.as_ref()?;
        let subst = r.generics.iter().map(|g| g.name.name.clone()).zip(args.iter().cloned()).collect();
        Some(self.declared_value(d.file, subst, x, ty))
    }

    fn record_lit(&mut self, fields: &[(x_syntax::ast::Ident, Expr)], rest: Option<&Expr>, ty: &Ty, dest: Option<Own>) -> V {
        let st = self.cx.tys.strip(ty);
        let info = self.cx.tys.info(&st);
        let Shape::Record(fs) = info.shape.clone() else { return V::z() };
        let s = self.b.slot(info.size(), info.align());
        let written = self.written_fields(&st, None);
        // 先求旧值。只保留没被替换的字段，在明写的表达式可能改动旧值时先复制。
        if let Some(x) = rest {
            let old = self.expr_to(x, &st);
            let Val::M(base) = old.v else { return V::z() };
            for f in &fs {
                if fields.iter().any(|(n, _)| n.name == f.name) {
                    continue;
                }
                let a = self.part_addr(base, f.offset(), f.boxed);
                let part = V { v: self.load_val(a, &f.ty), place: old.place, fresh: old.fresh };
                let v = self.steady(part, x, &f.ty, |me| me.changed_by(fields.iter().map(|(_, e)| e)));
                let val = self.placed(dest.unwrap_or(self.own), v, &f.ty);
                let a = self.part_put(s, f.offset(), dest.unwrap_or(self.own), &f.ty);
                self.store_val(a, val, &f.ty);
            }
        }
        for (i, f) in fs.iter().enumerate() {
            let v = if let Some((_, x)) = fields.iter().find(|(n, _)| n.name == f.name) {
                self.towards(dest, x, &f.ty)
            } else if rest.is_none() {
                let Some(v) = self.field_default(&st, i, &f.ty) else { continue };
                if let Some(o) = dest { V::fresh(self.placed(o, v, &f.ty)) } else { v }
            } else {
                continue;
            };
            self.check_written(v.v, &f.ty, written.get(i), &format!("field `{}`", f.name));
            let val = self.owned(v, &f.ty);
            let a = self.part_put(s, f.offset(), dest.unwrap_or(self.own), &f.ty);
            self.store_val(a, val, &f.ty);
        }
        V::fresh(Val::M(s))
    }

    fn string(&mut self, segs: &[StrSeg]) -> V {
        if segs.iter().all(|s| matches!(s, StrSeg::Lit(_))) {
            let text: String = segs.iter().map(|s| if let StrSeg::Lit(t) = s { t.as_str() } else { "" }).collect();
            return V::fresh(Val::M(self.str_const(&text)));
        }
        let owner = self.owner();
        let sb = self.b.slot(24, 8);
        self.push_segs(owner, sb, segs);
        V::fresh(Val::M(self.sb_string(sb)))
    }

    /// 把各段写进构造器。
    pub fn push_segs(&mut self, owner: Value, sb: Value, segs: &[StrSeg]) {
        for s in segs {
            match s {
                StrSeg::Lit(t) => {
                    if !t.is_empty() {
                        let (p, n) = self.text(t);
                        self.call_rt("x.rt.sb_push", &[owner, sb, p, n], &[]);
                    }
                }
                StrSeg::Interp(x) => {
                    let t = self.ty_of(x);
                    let v = self.expr(x);
                    self.fmt_append(owner, sb, v.v, &t);
                }
            }
        }
    }

    /// 字符串常量：`{ data, len }`。
    pub fn str_const(&mut self, t: &str) -> Value {
        let (p, n) = self.text(t);
        let s = self.b.slot(16, 8);
        self.b.store(p, s, 0);
        self.b.store(n, s, 8);
        s
    }

    /// 构造器里的内容当作字符串。
    pub fn sb_string(&mut self, sb: Value) -> Value {
        let p = self.b.load(MType::Ptr, sb, 0);
        let n = self.b.load(MType::I64, sb, 8);
        let s = self.b.slot(16, 8);
        self.b.store(p, s, 0);
        self.b.store(n, s, 8);
        s
    }

    /// 字符串的地址和字节数。
    pub fn str_parts(&mut self, v: Val) -> (Value, Value) {
        match v {
            Val::M(a) => (self.b.load(MType::Ptr, a, 0), self.b.load(MType::I64, a, 8)),
            _ => (self.b.null(), self.b.i64(0)),
        }
    }

    /// 把一个值格式化成字符串（`?` 的原因等）。
    pub fn format_one(&mut self, v: Val, ty: &Ty) -> (Value, Value) {
        let owner = self.owner();
        let sb = self.b.slot(24, 8);
        self.fmt_append(owner, sb, v, ty);
        let p = self.b.load(MType::Ptr, sb, 0);
        let n = self.b.load(MType::I64, sb, 8);
        (p, n)
    }

    /// 把值的文字追加到构造器 `sb`。
    pub fn fmt_append(&mut self, owner: Value, sb: Value, v: Val, ty: &Ty) {
        let st = self.cx.tys.strip(ty);
        let push = |me: &mut Self, s: &str| {
            let (p, n) = me.text(s);
            me.call_rt("x.rt.sb_push", &[owner, sb, p, n], &[]);
        };
        match (&st, v) {
            (Ty::Str, v) => {
                let (p, n) = self.str_parts(v);
                self.call_rt("x.rt.sb_push", &[owner, sb, p, n], &[]);
            }
            // 字节串不一定是 UTF-8，写成十六进制。
            (Ty::Bytes, v) => {
                let (p, n) = self.str_parts(v);
                self.call_rt("x.rt.fmt_hex", &[owner, sb, p, n], &[]);
            }
            (Ty::Int(k), Val::S(x)) => {
                let x = if k.bits() < 64 {
                    let op = if k.signed() { ConvertOp::Sext } else { ConvertOp::Uext };
                    self.b.conv(op, MType::I64, x)
                } else {
                    x
                };
                let f = if k.signed() { "x.rt.fmt_i64" } else { "x.rt.fmt_u64" };
                self.call_rt(f, &[owner, sb, x], &[]);
            }
            (Ty::Float(k), Val::S(x)) => {
                let (name, mt) = match k {
                    FloatK::F32 => ("native.fmt_f32", MType::F32),
                    FloatK::F64 => ("native.fmt_f64", MType::F64),
                };
                self.cx.extern_(name, &[MType::Ptr, mt], &[MType::Ptr, MType::I64]);
                let r = self.b.call(name, &[owner, x], &[MType::Ptr, MType::I64]);
                self.call_rt("x.rt.sb_push", &[owner, sb, r[0], r[1]], &[]);
            }
            (Ty::Bool, Val::S(x)) => {
                let (tp, tn) = self.text("true");
                let (fp, fnn) = self.text("false");
                let p = self.b.op1(Op::Select { cond: x, a: tp, b: fp }, MType::Ptr);
                let n = self.b.op1(Op::Select { cond: x, a: tn, b: fnn }, MType::I64);
                self.call_rt("x.rt.sb_push", &[owner, sb, p, n], &[]);
            }
            (Ty::Char, Val::S(x)) => {
                self.call_rt("x.rt.fmt_char", &[owner, sb, x], &[]);
            }
            (Ty::Duration, Val::S(x)) => {
                self.call_rt("x.rt.fmt_dur", &[owner, sb, x], &[]);
            }
            (Ty::Tokens, Val::S(x)) => {
                self.call_rt("x.rt.fmt_i64", &[owner, sb, x], &[]);
                push(self, "tok");
            }
            (Ty::Unit, _) => push(self, "()"),
            (Ty::RangeErr, _) => push(self, "RangeErr"),
            (Ty::OverBudget, _) => push(self, "OverBudget"),
            (Ty::Never | Ty::Unknown, _) => {}
            _ => {
                if self.repr(&st) == Repr::Zero && !matches!(self.cx.tys.info(&st).shape, Shape::Tagged { .. } | Shape::Record(_)) {
                    return;
                }
                let f = self.helper_fmt(&st);
                let a = self.to_mem(v, &st);
                self.b.call(&f, &[owner, sb, a], &[]);
            }
        }
    }

    // ------------------------------------------------------------ 运算

    fn unary(&mut self, op: UnOp, x: &Expr, ty: &Ty) -> V {
        if op == UnOp::Neg {
            // 带负号的字面量（可以有括号）：检查阶段只给整个表达式定了类型（types.md 2），这里直接算出负值。
            let mut inner = x;
            while let ExprKind::Paren(y) = &inner.kind {
                inner = y;
            }
            if let ExprKind::Int(s) = &inner.kind {
                return self.number(-parse_int(s).unwrap_or(0), ty);
            }
            if let ExprKind::Float(s) = &inner.kind {
                let t: String = s.chars().filter(|c| *c != '_').collect();
                let v: f64 = t.parse().unwrap_or(0.0);
                return match self.repr(ty) {
                    Repr::Scalar(m) if m.is_float() => V::fresh(Val::S(self.b.fconst(m, -v))),
                    _ => V::z(),
                };
            }
        }
        let v = self.expr(x);
        let Val::S(a) = v.v else { return v };
        let st = self.cx.tys.strip(ty);
        let r = match (op, &st) {
            (UnOp::Not, _) => {
                let z = self.b.i8(0);
                self.b.icmp(IntCC::Eq, a, z)
            }
            (UnOp::BitNot, _) => {
                let t = self.b.ty(a).unwrap_or(MType::I64);
                self.b.op1(Op::Unary { op: UnaryOp::Bnot, a }, t)
            }
            (UnOp::Neg, Ty::Float(_)) => {
                let t = self.b.ty(a).unwrap_or(MType::F64);
                self.b.op1(Op::Unary { op: UnaryOp::Fneg, a }, t)
            }
            (UnOp::Neg, _) => {
                let t = self.b.ty(a).unwrap_or(MType::I64);
                self.b.op1(Op::Unary { op: UnaryOp::InegS, a }, t)
            }
        };
        V::fresh(Val::S(r))
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr, ty: &Ty, pos: Pos) -> V {
        match op {
            BinOp::And | BinOp::Or => {
                let a = self.cond(l);
                let (end, vs) = self.b.block("logic", &[MType::I8]);
                let rhs = self.b.blk("rhs");
                if op == BinOp::And {
                    self.b.brif(a, rhs, &[], end, &[a]);
                } else {
                    self.b.brif(a, end, &[a], rhs, &[]);
                }
                self.b.switch_to(rhs);
                let b = self.cond(r);
                self.b.jump(end, &[b]);
                self.b.switch_to(end);
                return V::fresh(Val::S(vs[0]));
            }
            BinOp::Range | BinOp::RangeIncl => return self.unsupported(pos, "a range can only be used in for", ty),
            _ => {}
        }
        let ot = self.ty_of(l);
        let lv = self.expr(l);
        let lv = self.steady(lv, l, &ot, |me| me.changed_by([r]));
        let rv = self.expr(r);
        let st = self.cx.tys.strip(&ot);
        match op {
            BinOp::Eq | BinOp::Ne => {
                let e = self.equal(lv.v, rv.v, &ot);
                if op == BinOp::Eq {
                    return V::fresh(Val::S(e));
                }
                let z = self.b.i8(0);
                return V::fresh(Val::S(self.b.icmp(IntCC::Eq, e, z)));
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let c = self.order(op, lv.v, rv.v, &st);
                return V::fresh(Val::S(c));
            }
            _ => {}
        }
        let (Val::S(a), Val::S(b)) = (lv.v, rv.v) else { return self.dummy(ty) };
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            return self.shift(op, a, &st, r, b);
        }
        let bop = match (&st, op) {
            (_, BinOp::BitAnd) => BinaryOp::Band,
            (_, BinOp::BitOr) => BinaryOp::Bor,
            (_, BinOp::BitXor) => BinaryOp::Bxor,
            (_, BinOp::Add) => add_op(&st),
            (Ty::Float(_), BinOp::Sub) => BinaryOp::Fsub,
            (Ty::Float(_), BinOp::Mul) => BinaryOp::Fmul,
            (Ty::Float(_), BinOp::Div) => BinaryOp::Fdiv,
            (Ty::Int(k), _) if !k.signed() => match op {
                BinOp::Sub => BinaryOp::IsubU,
                BinOp::Mul => BinaryOp::ImulU,
                BinOp::Div => BinaryOp::Udiv,
                _ => BinaryOp::Urem,
            },
            (_, BinOp::Sub) => BinaryOp::IsubS,
            (_, BinOp::Mul) => BinaryOp::ImulS,
            (_, BinOp::Div) => BinaryOp::Sdiv,
            _ => BinaryOp::Srem,
        };
        V::fresh(Val::S(self.b.bin(bop, a, b)))
    }

    /// 整数换成另一种宽度：变窄时只留低位，变宽时按原来有没有符号补齐。
    fn resize(&mut self, x: Value, from: IntK, to: MType) -> Value {
        match to.bytes() * 8 {
            b if b < from.bits() => self.b.conv(ConvertOp::Itrunc, to, x),
            b if b == from.bits() => x,
            _ => self.b.conv(if from.signed() { ConvertOp::Sext } else { ConvertOp::Uext }, to, x),
        }
    }

    /// 移位：位数是负的，或者不小于左边的位宽，就断线。写在源码里的位数检查过了。
    fn shift(&mut self, op: BinOp, a: Value, st: &Ty, by: &Expr, n: Value) -> V {
        let Ty::Int(k) = *st else { return V::fresh(Val::S(a)) };
        let Ty::Int(nk) = self.cx.tys.strip(&self.ty_of(by)) else { return V::fresh(Val::S(a)) };
        let mut lit = by;
        while let ExprKind::Paren(x) = &lit.kind {
            lit = x;
        }
        if !matches!(lit.kind, ExprKind::Int(_)) {
            // 有符号的负数扩展以后按无符号看很大，一次比较就够。
            let wide = self.resize(n, nk, MType::I64);
            let bits = self.b.i64(i128::from(k.bits()));
            let ok = self.b.icmp(IntCC::Ult, wide, bits);
            let (go, bad) = (self.b.blk("shift"), self.b.blk("shift_bad"));
            self.b.brif(ok, go, &[], bad, &[]);
            self.b.switch_to(bad);
            self.fail_text(&format!("shift amount is not between 0 and {}", k.bits() - 1));
            self.b.switch_to(go);
        }
        let t = self.b.ty(a).unwrap_or(MType::I64);
        let n = self.resize(n, nk, t);
        let bop = match op {
            BinOp::Shl => BinaryOp::Ishl,
            _ if k.signed() => BinaryOp::Sshr,
            _ => BinaryOp::Ushr,
        };
        V::fresh(Val::S(self.b.bin(bop, a, n)))
    }

    /// 整数的内置方法（types.md 附录 A）。
    fn int_method(&mut self, base: &Expr, k: IntK, n: &str, a0: Option<&Expr>, ty: &Ty, pos: Pos) -> V {
        let bt = self.ty_of(base);
        let v = self.expr(base);
        let v = self.steady(v, base, &bt, |me| me.changed_by(a0));
        let Val::S(x) = v.v else { return self.dummy(ty) };
        let t = self.b.ty(x).unwrap_or(MType::I64);
        let zero = self.b.iconst(t, 0);
        let want = if matches!(n, "pow" | "rotate_left" | "rotate_right") { Ty::Int(IntK::I64) } else { bt.clone() };
        let arg = match a0 {
            Some(a) => match self.expr_to(a, &want).v {
                Val::S(y) => y,
                _ => return self.dummy(ty),
            },
            None => zero,
        };
        let one = |s: Value| V::fresh(Val::S(s));
        match n {
            "wrapping_add" => one(self.b.bin(BinaryOp::Iadd, x, arg)),
            "wrapping_sub" => one(self.b.bin(BinaryOp::Isub, x, arg)),
            "wrapping_mul" => one(self.b.bin(BinaryOp::Imul, x, arg)),
            "checked_add" | "checked_sub" | "checked_mul" => {
                let (r, ok) = self.checked(n, k, t, x, arg);
                let at = self.b.slot(8, 8);
                self.b.store(r, at, 0);
                V::fresh(Val::M(self.map_some(ty, ok, |_| at, &bt)))
            }
            "abs" => {
                let neg = self.b.icmp(IntCC::Slt, x, zero);
                let (end, vs) = self.b.block("abs", &[t]);
                let flip = self.b.blk("negate");
                self.b.brif(neg, flip, &[], end, &[x]);
                self.b.switch_to(flip);
                let y = self.b.op1(Op::Unary { op: UnaryOp::InegS, a: x }, t);
                self.b.jump(end, &[y]);
                self.b.switch_to(end);
                one(vs[0])
            }
            "pow" => one(self.int_pow(k, t, x, arg)),
            "rotate_left" | "rotate_right" => {
                // XIR 的移位数按位宽取模，所以 `-n` 就是“位宽 - n”。
                let by = self.resize(arg, IntK::I64, t);
                let back = self.b.bin(BinaryOp::Isub, zero, by);
                let (l, r) = if n == "rotate_left" { (by, back) } else { (back, by) };
                let hi = self.b.bin(BinaryOp::Ishl, x, l);
                let lo = self.b.bin(BinaryOp::Ushr, x, r);
                one(self.b.bin(BinaryOp::Bor, hi, lo))
            }
            "count_ones" | "leading_zeros" | "trailing_zeros" => {
                // 按无符号扩展到 64 位再数。
                let bits = k.bits();
                let mut w = if bits < 64 { self.b.conv(ConvertOp::Uext, MType::I64, x) } else { x };
                if n == "trailing_zeros" {
                    if bits < 64 {
                        let stop = self.b.i64(1i128 << bits);
                        w = self.b.bin(BinaryOp::Bor, w, stop);
                    }
                    // 最低的 1 下面的那些位。
                    let (z, o) = (self.b.i64(0), self.b.i64(1));
                    let neg = self.b.bin(BinaryOp::Isub, z, w);
                    let low = self.b.bin(BinaryOp::Band, w, neg);
                    w = self.b.bin(BinaryOp::Isub, low, o);
                } else if n == "leading_zeros" {
                    // 最高的 1 以下全填成 1。
                    for s in [1, 2, 4, 8, 16, 32] {
                        let s = self.b.i64(s);
                        let y = self.b.bin(BinaryOp::Ushr, w, s);
                        w = self.b.bin(BinaryOp::Bor, w, y);
                    }
                }
                let c = self.ones(w);
                if n == "leading_zeros" {
                    let b = self.b.i64(i128::from(bits));
                    return one(self.b.bin(BinaryOp::Isub, b, c));
                }
                one(c)
            }
            _ => self.unsupported(pos, &format!("method `{n}`"), ty),
        }
    }

    /// 64 位里有几个 1。
    fn ones(&mut self, x: Value) -> Value {
        let mask = |me: &mut Self, v: Value, m: u64| {
            let m = me.b.i64(i128::from(m as i64));
            me.b.bin(BinaryOp::Band, v, m)
        };
        let down = |me: &mut Self, v: Value, n: i128| {
            let n = me.b.i64(n);
            me.b.bin(BinaryOp::Ushr, v, n)
        };
        let half = down(self, x, 1);
        let half = mask(self, half, 0x5555_5555_5555_5555);
        let x = self.b.bin(BinaryOp::Isub, x, half);
        let (a, b) = (mask(self, x, 0x3333_3333_3333_3333), down(self, x, 2));
        let b = mask(self, b, 0x3333_3333_3333_3333);
        let x = self.b.bin(BinaryOp::Iadd, a, b);
        let y = down(self, x, 4);
        let x = self.b.bin(BinaryOp::Iadd, x, y);
        let x = mask(self, x, 0x0f0f_0f0f_0f0f_0f0f);
        let all = self.b.i64(0x0101_0101_0101_0101);
        let x = self.b.bin(BinaryOp::Imul, x, all);
        down(self, x, 56)
    }

    /// 回绕的结果，和它对不对（`i8`）。
    fn checked(&mut self, n: &str, k: IntK, t: MType, x: Value, y: Value) -> (Value, Value) {
        let bits = k.bits();
        let zero = self.b.iconst(t, 0);
        match n {
            "checked_add" | "checked_sub" => {
                let add = n == "checked_add";
                let r = self.b.bin(if add { BinaryOp::Iadd } else { BinaryOp::Isub }, x, y);
                let ok = if k.signed() {
                    // 加：两个加数同号，结果却变了号，才是溢出；减：两个数异号，结果和被减数不同号。
                    let a = self.b.bin(BinaryOp::Bxor, x, r);
                    let b = self.b.bin(BinaryOp::Bxor, if add { y } else { x }, if add { r } else { y });
                    let both = self.b.bin(BinaryOp::Band, a, b);
                    self.b.icmp(IntCC::Sge, both, zero)
                } else if add {
                    self.b.icmp(IntCC::Uge, r, x)
                } else {
                    self.b.icmp(IntCC::Uge, x, y)
                };
                (r, ok)
            }
            _ if bits < 64 => {
                // 在 64 位里乘不会溢出：结果换窄再换回来不变就是对的。
                let ext = if k.signed() { ConvertOp::Sext } else { ConvertOp::Uext };
                let (a, b) = (self.b.conv(ext, MType::I64, x), self.b.conv(ext, MType::I64, y));
                let wide = self.b.bin(BinaryOp::Imul, a, b);
                let r = self.b.conv(ConvertOp::Itrunc, t, wide);
                let back = self.b.conv(ext, MType::I64, r);
                let ok = self.b.icmp(IntCC::Eq, back, wide);
                (r, ok)
            }
            _ => {
                // 64 位：除回去看一样不一样。先排除 0，有符号的再排除 -1（最小值除以 -1 会断线）。
                let r = self.b.bin(BinaryOp::Imul, x, y);
                let (end, vs) = self.b.block("mul_ok", &[MType::I8]);
                let (test, more) = (self.b.blk("mul_test"), self.b.blk("mul_back"));
                let yes = self.b.i8(1);
                let z = self.b.icmp(IntCC::Eq, x, zero);
                self.b.brif(z, end, &[yes], test, &[]);
                self.b.switch_to(test);
                if k.signed() {
                    let minus = self.b.iconst(t, -1);
                    let least = self.b.iconst(t, k.range().0);
                    let m = self.b.icmp(IntCC::Eq, x, minus);
                    let fine = self.b.icmp(IntCC::Ne, y, least);
                    self.b.brif(m, end, &[fine], more, &[]);
                } else {
                    self.b.jump(more, &[]);
                }
                self.b.switch_to(more);
                let q = self.b.bin(if k.signed() { BinaryOp::Sdiv } else { BinaryOp::Udiv }, r, x);
                let same = self.b.icmp(IntCC::Eq, q, y);
                self.b.jump(end, &[same]);
                self.b.switch_to(end);
                (r, vs[0])
            }
        }
    }

    /// 整数的乘方：反复平方，溢出就断线。指数是负数时断线。
    fn int_pow(&mut self, k: IntK, t: MType, x: Value, n: Value) -> Value {
        let mul = if k.signed() { BinaryOp::ImulS } else { BinaryOp::ImulU };
        let (zero, one, unit) = (self.b.i64(0), self.b.i64(1), self.b.iconst(t, 1));
        let bad = self.b.blk("pow_bad");
        let (head, h) = self.b.block("pow", &[MType::I64, t, t]);
        let (end, out) = self.b.block("pow_end", &[t]);
        let neg = self.b.icmp(IntCC::Slt, n, zero);
        self.b.brif(neg, bad, &[], head, &[n, x, unit]);
        self.b.switch_to(bad);
        self.fail_text("the power of an integer must not be negative");
        self.b.switch_to(head);
        let (left, base, acc) = (h[0], h[1], h[2]);
        let more = self.b.blk("pow_more");
        let z = self.b.icmp(IntCC::Eq, left, zero);
        self.b.brif(z, end, &[acc], more, &[]);
        self.b.switch_to(more);
        let odd = self.b.bin(BinaryOp::Band, left, one);
        let odd = self.b.icmp(IntCC::Ne, odd, zero);
        let take = self.b.blk("pow_take");
        let (next, acc2) = self.b.block("pow_next", &[t]);
        self.b.brif(odd, take, &[], next, &[acc]);
        self.b.switch_to(take);
        let a = self.b.bin(mul, acc, base);
        self.b.jump(next, &[a]);
        self.b.switch_to(next);
        let left = self.b.bin(BinaryOp::Ushr, left, one);
        // 已经乘完就不再平方，免得白白溢出。
        let square = self.b.blk("pow_square");
        let z = self.b.icmp(IntCC::Eq, left, zero);
        self.b.brif(z, end, &[acc2[0]], square, &[]);
        self.b.switch_to(square);
        let base = self.b.bin(mul, base, base);
        self.b.jump(head, &[left, base, acc2[0]]);
        self.b.switch_to(end);
        out[0]
    }

    /// 比较大小（`i8`）。
    pub(crate) fn order(&mut self, op: BinOp, a: Val, b: Val, st: &Ty) -> Value {
        match (st, a, b) {
            (Ty::Adt(..) | Ty::Opt(_) | Ty::List(_) | Ty::Bytes | Ty::Bool, x, y) => {
                let f = self.helper_cmp(st);
                let ap = self.to_mem(x, st);
                let bp = self.to_mem(y, st);
                let c = self.b.call(&f, &[ap, bp], &[MType::I32])[0];
                let z = self.b.i32(0);
                let cc = match op {
                    BinOp::Lt => IntCC::Slt,
                    BinOp::Le => IntCC::Sle,
                    BinOp::Gt => IntCC::Sgt,
                    _ => IntCC::Sge,
                };
                self.b.icmp(cc, c, z)
            }
            (Ty::Float(_), Val::S(x), Val::S(y)) => {
                let cond = match op {
                    BinOp::Lt => FloatCC::Lt,
                    BinOp::Le => FloatCC::Le,
                    BinOp::Gt => FloatCC::Gt,
                    _ => FloatCC::Ge,
                };
                self.b.op1(Op::Fcmp { cond, a: x, b: y }, MType::I8)
            }
            (Ty::Str, a, b) => {
                let (ap, an) = self.str_parts(a);
                let (bp, bn) = self.str_parts(b);
                let c = self.call_rt("x.rt.str_cmp", &[ap, an, bp, bn], &[MType::I32])[0];
                let z = self.b.i32(0);
                let cc = match op {
                    BinOp::Lt => IntCC::Slt,
                    BinOp::Le => IntCC::Sle,
                    BinOp::Gt => IntCC::Sgt,
                    _ => IntCC::Sge,
                };
                self.b.icmp(cc, c, z)
            }
            (_, Val::S(x), Val::S(y)) => {
                let signed = match st {
                    Ty::Int(k) => k.signed(),
                    Ty::Char => false,
                    _ => true,
                };
                let cc = match (op, signed) {
                    (BinOp::Lt, true) => IntCC::Slt,
                    (BinOp::Le, true) => IntCC::Sle,
                    (BinOp::Gt, true) => IntCC::Sgt,
                    (_, true) => IntCC::Sge,
                    (BinOp::Lt, false) => IntCC::Ult,
                    (BinOp::Le, false) => IntCC::Ule,
                    (BinOp::Gt, false) => IntCC::Ugt,
                    (_, false) => IntCC::Uge,
                };
                self.b.icmp(cc, x, y)
            }
            _ => self.b.i8(0),
        }
    }

    // ------------------------------------------------------------ 调用

    fn call(&mut self, e: &Expr, ty: &Ty, dest: Option<Own>) -> V {
        let ExprKind::Call { callee, args } = &e.kind else { return V::z() };
        let who = self.cx.typed.calls.get(&key(e)).cloned();
        match who {
            Some(Callee::Tool { strand, name }) => self.call_tool(e, callee, &strand, &name, args, ty),
            Some(Callee::Item { file, item, targs }) => {
                let targs: Vec<Ty> = targs.iter().map(|t| self.sub(t)).collect();
                let is_act = matches!(self.cx.w.files[file].ast.as_ref().map(|a| &a.items[item].kind), Some(x_syntax::ast::ItemKind::Act(_)));
                if is_act {
                    return self.do_item_act(file, item, targs, args, ty);
                }
                let native = matches!(self.cx.w.files[file].ast.as_ref().map(|a| &a.items[item].kind), Some(x_syntax::ast::ItemKind::Fn(fd)) if fd.native);
                if native {
                    if self.cx.w.std_mods.get("json") == Some(&self.cx.w.files[file].module) {
                        return self.json_native(file, item, targs, args, ty);
                    }
                    return self.native_call(e.pos, file, item, args, ty);
                }
                let job = Job::Item { file, item, targs };
                let recv = match &callee.kind {
                    ExprKind::Field { base, .. } if !self.cx.typed.refs.contains_key(&key(callee.as_ref())) && self.is_method_call(file, item) => {
                        Some(base.as_ref())
                    }
                    _ => None,
                };
                self.call_job(job, recv, args, ty)
            }
            Some(Callee::Member(i)) => {
                let st = self.cx.st.as_ref().expect("a member of a strand");
                if matches!(st.member(i), x_syntax::ast::MemberKind::Act(_)) {
                    return self.do_member_act(i, args, ty);
                }
                self.call_job(Job::Member { idx: i }, None, args, ty)
            }
            Some(Callee::Iface { iface, name }) => {
                let ExprKind::Field { base, .. } = &callee.kind else { return self.dummy(ty) };
                // 测试里的 `h.键.成员(...)`（testing.md 3.2）。
                if let ExprKind::Field { base: hb, name: gk } = &base.kind {
                    if let Ty::Handle(sid) = self.ty_of(hb) {
                        return self.serve(e, hb, &sid, &gk.name, &iface, &name, args, ty);
                    }
                }
                let ExprKind::Name(k) = &base.kind else { return self.unsupported(e.pos, "a member of a dependency must be called through its dependency key", ty) };
                // 遍历 `many` 依赖的循环变量（types.md 9.6）：键是那个依赖的，调用哪一根由变量说明。
                let many = self.cx.typed.many.get(&x_sema::typed::key(&**base)).cloned();
                match many {
                    Some(need) => self.call_iface(&need, Some(k), &iface, &name, args, ty),
                    None => self.call_iface(k, None, &iface, &name, args, ty),
                }
            }
            Some(Callee::Builtin(n)) => {
                let ExprKind::Field { base, .. } = &callee.kind else { return self.dummy(ty) };
                self.builtin(base, &n, args, ty, e.pos)
            }
            Some(Callee::Prelude(n)) => self.prelude(&n, args, ty, e.pos, dest),
            Some(Callee::Variant { name, .. }) => {
                let Some(vi) = self.cx.tys.variant_index(ty, &name) else { return self.dummy(ty) };
                let fields = match &self.cx.tys.info(ty).shape {
                    Shape::Tagged { variants, .. } => variants[vi].1.clone(),
                    _ => Vec::new(),
                };
                let params: Vec<(String, Ty)> = fields.iter().map(|f| (f.name.clone(), f.ty.clone())).collect();
                let at = self.cx.tys.strip(ty);
                let written = self.written_fields(&at, Some(&name));
                let mut vals = Vec::new();
                for (k, (pn, pt)) in params.iter().enumerate() {
                    let v = match arg_for(args, &params, k) {
                        Some(a) => {
                            let v = self.towards(dest, a, pt);
                            self.check_written(v.v, pt, written.get(k), &format!("`{pn}` of `{name}`"));
                            self.owned(v, pt)
                        }
                        None => self.dummy(pt).v,
                    };
                    vals.push((v, pt.clone()));
                }
                V::fresh(self.tagged_in(dest.unwrap_or(self.own), ty, vi as i128, &vals))
            }
            Some(Callee::Distinct(_)) => match args.first() {
                Some(a) => {
                    let base = self.cx.tys.strip(ty);
                    let v = self.towards(dest, &a.value, &base);
                    let written = self.written_base(ty);
                    let name = if let Ty::Adt(id, _) = ty { id.name.clone() } else { "value".into() };
                    self.check_written(v.v, &base, written.as_ref(), &format!("`{name}`"));
                    v
                }
                None => self.dummy(ty),
            },
            None => {
                let what = match &callee.kind {
                    ExprKind::Field { base, name } => match &base.kind {
                        ExprKind::Name(m) => format!("`{m}.{}`", name.name),
                        _ => format!("`{}`", name.name),
                    },
                    ExprKind::Name(n) => format!("`{n}`"),
                    _ => "this".into(),
                };
                self.unsupported(e.pos, &format!("calling {what}"), ty)
            }
        }
    }

    /// 调用标准库的 `native fn`（spec/std.md 第 2 节）：只换个类型的几个由降级直接生成，其余是 `extern func @native.模块_函数`，
    /// 参数是 `owner`、（结果在内存里时）结果槽、各个参数（按普通函数的约定）。`pos` 是调用的位置，报错用它：
    /// 声明在标准库里，和正在降级的不是同一个文件。
    fn native_call(&mut self, pos: Pos, file: usize, item: usize, args: &[Arg], ty: &Ty) -> V {
        let w = self.cx.w;
        let module = &w.modules[w.files[file].module].name;
        let short = module.strip_prefix("std.").unwrap_or(module).to_string();
        let Some(x_syntax::ast::ItemKind::Fn(fd)) = w.files[file].ast.as_ref().map(|a| &a.items[item].kind) else { return self.dummy(ty) };
        let fname = fd.sig.name.name.clone();
        let sig = self.cx.tys.q.item_sig(file, item);
        let vals = self.args(args, &sig.params, &Changes::default());
        // 测试用的宿主操作（xir.md 14.2）。
        if short == "testing" {
            return self.testing_native(pos, &fname, vals, ty);
        }
        // 换掉自己（xir.md 7.6）：`{ status: I64 @0, reason: String @8 }`，宿主只写 reason。
        if short == "upgrade" {
            if !self.cx.v2 {
                let what = if fname == "inserted" { "listing inserted plugins in xir 0.1" } else { "replacing the strand itself in xir 0.1" };
                return self.unsupported(pos, what, ty);
            }
            // 这根线插入过、现在还在的线（xir.md 7.8）。
            if fname == "inserted" {
                return V::fresh(Val::S(self.b.host1(Host::Inserted)));
            }
            let ret = self.b.slot(24, 8);
            let why = self.b.padd(ret, 8);
            let op = match (fname.as_str(), vals.as_slice()) {
                ("request", [p]) => {
                    let (path, len) = self.str_parts(p.v);
                    Host::Reweave { path, len, why }
                }
                _ => Host::ReweaveError { why },
            };
            let r = self.b.host1(op);
            let status = self.b.conv(ConvertOp::Sext, MType::I64, r);
            self.b.store(status, ret, 0);
            return V::fresh(Val::M(ret));
        }
        // 连接字符串（rt.xir）。
        if let ("text", "concat", [parts, sep]) = (short.as_str(), fname.as_str(), vals.as_slice()) {
            let Val::S(hdr) = parts.v else { return self.dummy(ty) };
            let (p, n) = self.str_parts(sep.v);
            let o = self.owner();
            let r = self.call_rt("x.rt.str_join", &[o, hdr, p, n], &[MType::Ptr, MType::I64]);
            let s = self.b.slot(16, 8);
            self.b.store(r[0], s, 0);
            self.b.store(r[1], s, 8);
            return V::fresh(Val::M(s));
        }
        // 时钟由宿主提供（std.md 第 2 节，xir.md 7.3）；xir 0.1 没有这两个操作，仍调用原生函数。
        if let (true, "time", "now_ns" | "mono_ns") = (self.cx.v2, short.as_str(), fname.as_str()) {
            let v = self.b.host1(if fname == "now_ns" { Host::Now } else { Host::Mono });
            return V::fresh(Val::S(v));
        }
        // 机器表示相同的换类型：Duration 与 I64 都是 i64，Char 与 U32 都是 i32。
        if matches!((short.as_str(), fname.as_str()), ("time", "from_ns" | "to_ns") | ("text", "code" | "char_of")) {
            return match vals.into_iter().next() {
                Some(v) => V::fresh(v.v),
                None => self.dummy(ty),
            };
        }
        // 小数和它的二进制样子。
        if let ("math", "to_bits" | "from_bits", [V { v: Val::S(x), .. }]) = (short.as_str(), fname.as_str(), vals.as_slice()) {
            let to = if fname == "to_bits" { MType::I64 } else { MType::F64 };
            return V::fresh(Val::S(self.b.conv(ConvertOp::Bitcast, to, *x)));
        }
        let name = format!("native.{short}_{fname}");
        let abi = self.abi(&sig);
        let mut params = vec![MType::Ptr];
        params.extend(abi.params.iter().copied());
        self.cx.extern_(&name, &params, &abi.rets);
        // 结果是一个数或真假时不分配内存，不用主人。去取的话，循环的每一轮都会白白单开一个（rounds.rs）。
        let plain = self.cx.v2 && matches!(abi.rets[..], [t] if t != MType::Ptr);
        let o = if plain { self.b.null() } else { self.owner() };
        let mut call_args = vec![o];
        let out = if abi.out {
            let lay = self.cx.tys.info(ty).lay;
            let s = self.b.slot(lay.size, lay.align);
            call_args.push(s);
            Some(s)
        } else {
            None
        };
        for (v, (_, pt)) in vals.into_iter().zip(sig.params.iter()) {
            self.push_arg(v, pt, false, &mut call_args);
        }
        let r = self.b.call(&name, &call_args, &abi.rets);
        match (out, r.first()) {
            (Some(s), _) => V::fresh(Val::M(s)),
            (None, Some(&x)) => V::fresh(Val::S(x)),
            (None, None) => V::z(),
        }
    }

    /// `reweave { replace self with 路径 }`：调用 `std.upgrade` 的 `replace_self`（std/x/upgrade.x）。
    fn reweave_self(&mut self, path: &Expr, ty: &Ty) -> V {
        if !self.cx.v2 {
            return self.unsupported(path.pos, "replacing the strand itself in xir 0.1", ty);
        }
        let Some(job) = self.upgrade_fn("replace_self") else { return self.dummy(ty) };
        let v = self.expr_to(path, &Ty::Str);
        let (sig, _) = self.cx.job_sig(&job);
        let (name, step) = self.want_callee(job);
        self.call_local(&name, &sig, &[], &[v], step, false)
    }

    /// `std.upgrade` 里的私有函数。
    fn upgrade_fn(&self, name: &str) -> Option<Job> {
        let w = self.cx.w;
        let file = w.std_mods.get("upgrade").and_then(|&m| w.modules[m].files.first().copied())?;
        let items = &w.files[file].ast.as_ref()?.items;
        let item = items.iter().position(|i| matches!(&i.kind, x_syntax::ast::ItemKind::Fn(f) if f.sig.name.name == name))?;
        Some(Job::Item { file, item, targs: Vec::new() })
    }

    /// 当场就做的 `reweave`：换别的线、装插件、拆插件（xir.md 7.7、7.8）。`texts` 是各行的路径或者全名，`op` 写出宿主操作。
    /// 宿主的回答和 `std.upgrade` 的 `Reply` 布局相同（代码写在清零过的 8 字节的低 4 字节里），交给它的 `outcome` 换成 `Result`。
    fn reweave_now<'e>(&mut self, texts: impl Iterator<Item = &'e Expr>, pos: Pos, ty: &Ty, op: impl FnOnce(Value, Value, Value) -> Host) -> V {
        if !self.cx.v2 {
            return self.unsupported(pos, "replacing, inserting or retiring with `reweave` in xir 0.1", ty);
        }
        // 会等待的函数还有一个普通版本，给不是状态机的代码调用。那些地方都不能换别的线（X0442，types.md 8.7），
        // 所以执行不到这里；宿主操作也没有阻塞的写法（xir.md 7.7）。
        if self.stepping.is_none() {
            self.fail_text("other strands can only be replaced, inserted or retired in a state machine");
            return self.dummy(ty);
        }
        let Some(job) = self.upgrade_fn("outcome") else { return self.dummy(ty) };
        let (sig, _) = self.cx.job_sig(&job);
        let Some(reply) = sig.params.first().map(|(_, t)| t.clone()) else { return self.dummy(ty) };
        let mut vals = Vec::new();
        for x in texts {
            vals.push(self.expr_to(x, &Ty::Str).v);
        }
        let list = self.b.slot(16 * vals.len() as u64, 8);
        for (i, v) in vals.into_iter().enumerate() {
            let at = self.b.padd(list, 16 * i as i64);
            self.store_val(at, v, &Ty::Str);
        }
        let out = self.b.slot(24, 8);
        let r = self.wait_host(3, |cell| op(list, out, cell));
        self.b.cancel_unless_zero(r);
        let got = V::fresh(self.load_val(out, &reply));
        let (name, step) = self.want_callee(job);
        self.call_local(&name, &sig, &[], &[got], step, false)
    }

    /// `wait 膜.字段 != 旧值 [within 时长]`（xir.md 7.4）。宿主把新的值写进 `dst`。
    fn wait_field(&mut self, field: &Expr, old: &Expr, within: Option<&Expr>, ty: &Ty) -> V {
        if !self.cx.v2 {
            return self.unsupported(field.pos, "waiting for a membrane field to change in xir 0.1", ty);
        }
        let ft = self.ty_of(field);
        let (ExprKind::Field { base, name }, i) = (&field.kind, self.cx.tys.info(&ft)) else { return self.dummy(ty) };
        let ExprKind::Name(k) = &base.kind else { return self.dummy(ty) };
        let target = KeyRef { key: k.clone(), name: name.name.clone(), pos: x_xir::Pos::default() };
        let was = self.expr_to(old, &ft);
        let last = self.b.slot(i.size(), i.align());
        self.store_val(last, was.v, &ft);
        let nanos = match within.map(|w| self.expr(w).v) {
            // 宿主用 -1 表示不限时；算出来是负数的时限等于 0：只看一眼。
            Some(Val::S(n)) => {
                let z = self.b.i64(0);
                let neg = self.b.icmp(IntCC::Slt, n, z);
                self.b.op1(Op::Select { cond: neg, a: z, b: n }, MType::I64)
            }
            _ => self.b.i64(-1),
        };
        // 结果直接写进返回值的位置：有时限时是 `Result` 里的值。
        let ri = self.cx.tys.info(ty);
        let res = self.b.slot(ri.size(), ri.align());
        let p = if within.is_some() { self.payload_off(ty) } else { 0 };
        let dst = self.b.padd(res, p as i64);
        let r = if self.stepping.is_some() {
            self.wait_host(3, |c| Host::FieldWait { target, old: last, nanos, dst, cell: Some(c) })
        } else {
            self.b.host1(Host::FieldWait { target, old: last, nanos, dst, cell: None })
        };
        if within.is_none() {
            self.b.cancel_unless_zero(r);
            return V::fresh(self.load_val(res, ty));
        }
        let cancel = self.b.blk("wait_cancelled");
        let (end, tag) = self.b.block("wait_end", &[MType::I32]);
        let changed = self.b.blk("changed");
        let late = self.b.blk("too_late");
        self.b.switch(r, cancel, &[(0, changed), (2, late)]);
        self.b.switch_to(cancel);
        self.b.term_dead(Term::Cancel);
        for (b, n) in [(changed, 0), (late, 1)] {
            self.b.switch_to(b);
            let t = self.b.i32(n);
            self.b.jump(end, &[t]);
        }
        self.b.switch_to(end);
        self.b.store(tag[0], res, 0);
        V::fresh(self.load_val(res, ty))
    }

    fn is_method_call(&self, file: usize, item: usize) -> bool {
        matches!(
            self.cx.w.files[file].ast.as_ref().map(|a| &a.items[item].kind),
            Some(x_syntax::ast::ItemKind::Fn(fd)) if matches!(fd.owner, Some(x_syntax::ast::FnOwner::Receiver { .. }))
        )
    }

    /// 调用一个降级成 `local` 函数的 X 函数。
    pub fn call_job(&mut self, job: Job, recv: Option<&Expr>, args: &[Arg], _ty: &Ty) -> V {
        let (sig, _) = self.cx.job_sig(&job);
        let during = self.changed_by_call(&job, recv.filter(|_| sig.recv_mut));
        let new = self.cx.gives_new(&job);
        let (name, step) = self.want_callee(job);
        let ret_heap = self.cx.tys.has_mut_heap(&sig.ret);
        let mut rv = Vec::new();
        let vals;
        if let (Some(rt), Some(base)) = (&sig.recv, recv) {
            if sig.recv_mut {
                // 参数里的调用可能让接收者换了存放的地方：下标先求，地址最后算。
                let at = self.indexes(base);
                vals = self.args(args, &sig.params, &during);
                match self.place_at(base, &mut at.into_iter()) {
                    Some(p) => {
                        rv.push(p.addr);
                        let o = self.own_value(p.own);
                        rv.push(o);
                    }
                    None => {
                        let v = self.expr(base);
                        let a = self.to_mem(v.v, rt);
                        let o = self.owner();
                        rv.push(a);
                        rv.push(o);
                    }
                }
            } else {
                let v = self.expr_to(base, rt);
                let v = self.steady(v, base, rt, |me| {
                    let mut c = me.changed_by(args.iter().map(|a| &a.value));
                    c.extend(&during);
                    c
                });
                self.push_arg(v, rt, ret_heap, &mut rv);
                vals = self.args(args, &sig.params, &during);
            }
        } else {
            vals = self.args(args, &sig.params, &during);
        }
        self.call_local(&name, &sig, &rv, &vals, step, new)
    }

    /// 传一个参数：参数只读，直接传地址；但被调用的函数可能把它原样返回，这时来自可修改位置的值要先复制。
    pub fn push_arg(&mut self, v: V, t: &Ty, ret_heap: bool, out: &mut Vec<Value>) {
        let val = if v.place && ret_heap && self.cx.tys.has_mut_heap(t) { self.clone_val(v.v, t) } else { v.v };
        match (self.repr(t), val) {
            (Repr::Zero, _) => {}
            (Repr::Scalar(_), Val::S(x)) => out.push(x),
            (Repr::Mem, v) => {
                let a = self.to_mem(v, t);
                out.push(a);
            }
            (Repr::Scalar(m), _) => {
                let z = if m.is_float() { self.b.fconst(m, 0.0) } else if m == MType::Ptr { self.b.null() } else { self.b.iconst(m, 0) };
                out.push(z);
            }
        }
    }

    /// 参数记录：按参数的顺序组成记录（spec/xir.md 5.2），放在 `at` 处。返回记录的大小、对齐和各字段的偏移。
    pub fn arg_record(&mut self, params: &[(String, Ty)]) -> (u64, u64, Vec<u64>) {
        let lays: Vec<x_xir::xtype::Layout> = params.iter().map(|(_, t)| self.cx.tys.info(t).lay).collect();
        let (offs, lay) = x_xir::xtype::record(&lays);
        (lay.size, lay.align, offs)
    }

    // ------------------------------------------------------------ 预置函数

    fn prelude(&mut self, n: &str, args: &[Arg], ty: &Ty, pos: Pos, dest: Option<Own>) -> V {
        let a0 = args.first().map(|a| &a.value);
        match n {
            "choice.all" => {
                let Ty::List(et) = ty else { return self.dummy(ty) };
                let info = self.cx.tys.info(et);
                let Shape::Tagged { variants, .. } = &info.shape else { return self.dummy(ty) };
                self.new_list(variants.len(), ty, None, |fl, k, et| V::fresh(fl.make_tagged(et, k as i128, &[])))
            }
            "some" => {
                let Ty::Opt(x) = ty else { return self.dummy(ty) };
                let x = (**x).clone();
                let v = match a0 {
                    Some(a) => self.towards(dest, a, &x),
                    None => self.dummy(&x),
                };
                let val = self.owned(v, &x);
                V::fresh(self.tagged_in(dest.unwrap_or(self.own), ty, 1, &[(val, x)]))
            }
            "ok" | "err" => {
                let Ty::Res(t, e) = ty else { return self.dummy(ty) };
                let (inner, tag) = if n == "ok" { ((**t).clone(), 0) } else { ((**e).clone(), 1) };
                let v = match a0 {
                    Some(a) => self.towards(dest, a, &inner),
                    None => self.dummy(&inner),
                };
                let val = self.owned(v, &inner);
                V::fresh(self.tagged_in(dest.unwrap_or(self.own), ty, tag, &[(val, inner)]))
            }
            "log" | "fail" => {
                let v = match a0 {
                    Some(a) => self.expr_to(a, &Ty::Str),
                    None => V::fresh(Val::M(self.str_const(""))),
                };
                let (p, l) = self.str_parts(v.v);
                if n == "log" {
                    self.b.op0(Op::Host(Host::Log { text: p, len: l }));
                } else {
                    self.b.term_dead(Term::Fail { text: p, len: l });
                }
                V::z()
            }
            "copy" => match a0 {
                Some(a) => {
                    let v = self.expr_to(a, ty);
                    V::fresh(if let Some(own) = dest {
                        let owner = self.own_value(own);
                        self.clone_val_to(owner, v.v, ty)
                    } else {
                        self.clone_val(v.v, ty)
                    })
                }
                None => self.dummy(ty),
            },
            "widen" => {
                let Some(a) = a0 else { return self.dummy(ty) };
                let from = self.ty_of(a);
                let v = self.expr(a);
                let Val::S(x) = v.v else { return self.dummy(ty) };
                V::fresh(Val::S(self.widen(x, &from, ty)))
            }
            "narrow" => {
                let Some(a) = a0 else { return self.dummy(ty) };
                let from = self.ty_of(a);
                let v = self.expr(a);
                let Val::S(x) = v.v else { return self.dummy(ty) };
                let Ty::Res(t, _) = ty else { return self.dummy(ty) };
                let t = (**t).clone();
                self.narrow(x, &from, &t, ty)
            }
            "round" | "floor" | "ceil" | "trunc" => {
                let Some(a) = arg_for(args, &[("x".to_string(), Ty::Unknown)], 0).or(a0) else { return self.dummy(ty) };
                let from = self.ty_of(a);
                let v = self.expr(a);
                let Val::S(x) = v.v else { return self.dummy(ty) };
                let Ty::Res(t, _) = ty else { return self.dummy(ty) };
                let t = (**t).clone();
                let op = match n {
                    "floor" => UnaryOp::Ffloor,
                    "ceil" => UnaryOp::Fceil,
                    _ => UnaryOp::Ftrunc,
                };
                let ft = self.b.ty(x).unwrap_or(MType::F64);
                let mut r = self.b.op1(Op::Unary { op, a: x }, ft);
                if n == "round" {
                    // 四舍五入，正好一半时远离 0（types.md 第 4 节）。XIR 的 `fnearest` 一半时取偶数，不能用。
                    // 小数部分 `x - trunc(x)` 是精确的，不能写成 `trunc(x + 0.5)`：0.49999999999999994 会变成 1。
                    let frac = self.b.bin(BinaryOp::Fsub, x, r);
                    for (cond, half, step) in [(FloatCC::Ge, 0.5, 1.0), (FloatCC::Le, -0.5, -1.0)] {
                        let half = self.b.fconst(ft, half);
                        let step = self.b.fconst(ft, step);
                        let far = self.b.op1(Op::Fcmp { cond, a: frac, b: half }, MType::I8);
                        let next = self.b.bin(BinaryOp::Fadd, r, step);
                        r = self.b.select(far, next, r);
                    }
                }
                self.narrow(r, &from, &t, ty)
            }
            "wrap_to" => {
                let Some(a) = a0 else { return self.dummy(ty) };
                let from = self.cx.tys.strip(&self.ty_of(a));
                let v = self.expr(a);
                let (Val::S(x), Ty::Int(f), Repr::Scalar(t)) = (v.v, from, self.repr(ty)) else { return self.dummy(ty) };
                V::fresh(Val::S(self.resize(x, f, t)))
            }
            // 空指针就是空的映射（xir.md 3.1）。
            "Map.new" => V::fresh(Val::S(self.b.null())),
            "Bytes.of" | "Bytes.join" => {
                let of = n == "Bytes.of";
                let item = if of { Ty::Int(IntK::U8) } else { Ty::Bytes };
                let Some(a) = a0 else { return self.dummy(ty) };
                let v = self.expr_to(a, &Ty::List(Box::new(item)));
                let Val::S(hdr) = v.v else { return self.dummy(ty) };
                let owner = self.owner();
                let sb = self.b.slot(24, 8);
                if of {
                    let n = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                    let z = self.b.i64(0);
                    let some = self.b.icmp(IntCC::Sgt, n, z);
                    let have = self.b.blk("bytes_of");
                    let end = self.b.blk("bytes_end");
                    self.b.brif(some, have, &[], end, &[]);
                    self.b.switch_to(have);
                    let data = self.b.load(MType::Ptr, hdr, 0);
                    self.call_rt("x.rt.sb_push", &[owner, sb, data, n], &[]);
                    self.b.jump(end, &[]);
                    self.b.switch_to(end);
                } else {
                    let (p, n) = (self.b.null(), self.b.i64(0));
                    let r = self.call_rt("x.rt.str_join", &[owner, hdr, p, n], &[MType::Ptr, MType::I64]);
                    self.b.store(r[0], sb, 0);
                    self.b.store(r[1], sb, 8);
                }
                V::fresh(Val::M(self.sb_string(sb)))
            }
            _ => self.unsupported(pos, &format!("prelude function `{n}`"), ty),
        }
    }

    /// 不丢信息的转换。
    fn widen(&mut self, x: Value, from: &Ty, to: &Ty) -> Value {
        let (f, t) = (self.cx.tys.strip(from), self.cx.tys.strip(to));
        let Repr::Scalar(tm) = self.repr(&t) else { return x };
        match (&f, &t) {
            (Ty::Int(a), Ty::Int(b)) => {
                if a.bits() == b.bits() {
                    x
                } else {
                    self.b.conv(if a.signed() { ConvertOp::Sext } else { ConvertOp::Uext }, tm, x)
                }
            }
            (Ty::Int(a), Ty::Float(_)) => self.b.conv(if a.signed() { ConvertOp::Stof } else { ConvertOp::Utof }, tm, x),
            (Ty::Float(FloatK::F32), Ty::Float(FloatK::F64)) => self.b.op1(Op::Unary { op: UnaryOp::Fpromote, a: x }, MType::F64),
            _ => x,
        }
    }

    /// 可能装不下的转换：`Result[T, RangeErr]`。
    fn narrow(&mut self, x: Value, from: &Ty, to: &Ty, rty: &Ty) -> V {
        let (f, t) = (self.cx.tys.strip(from), self.cx.tys.strip(to));
        let Repr::Scalar(tm) = self.repr(&t) else { return self.dummy(rty) };
        let i = self.cx.tys.info(rty);
        let res = self.b.slot(i.size(), i.align());
        let p = self.payload_off(rty);
        let okb = self.b.blk("fits");
        let bad = self.b.blk("range_err");
        let end = self.b.blk("narrowed");
        match (&f, &t) {
            (Ty::Int(a), Ty::Int(b)) => {
                let (lo, hi) = b.range();
                let fm = self.b.ty(x).unwrap_or(MType::I64);
                // 在较宽的一边比较：先把 x 扩展到 64 位。
                let x64 = if a.bits() < 64 { self.b.conv(if a.signed() { ConvertOp::Sext } else { ConvertOp::Uext }, MType::I64, x) } else { x };
                let _ = fm;
                let mut checks = Vec::new();
                if a.signed() {
                    let (alo, ahi) = a.range();
                    if lo > alo {
                        let l = self.b.i64(lo);
                        checks.push(self.b.icmp(IntCC::Slt, x64, l));
                    }
                    if hi < ahi {
                        // hi 可能大于 i64 的最大值（U64），这时不用检查。
                        if hi <= i128::from(i64::MAX) {
                            let h = self.b.i64(hi);
                            checks.push(self.b.icmp(IntCC::Sgt, x64, h));
                        }
                    }
                } else {
                    let (_, ahi) = a.range();
                    if hi < ahi {
                        let h = self.b.i64(hi);
                        checks.push(self.b.icmp(IntCC::Ugt, x64, h));
                    }
                }
                let mut bad_c = self.b.i8(0);
                for c in checks {
                    bad_c = self.b.bin(BinaryOp::Bor, bad_c, c);
                }
                self.b.brif(bad_c, bad, &[], okb, &[]);
                self.b.switch_to(okb);
                let y = if b.bits() < 64 { self.b.conv(ConvertOp::Itrunc, tm, x64) } else { x64 };
                let pa = self.b.padd(res, p as i64);
                self.b.store(y, pa, 0);
                self.b.jump(end, &[]);
            }
            (Ty::Float(_), Ty::Int(b)) => {
                // 有小数部分、NaN 或超出范围时是错误。
                let fm = self.b.ty(x).unwrap_or(MType::F64);
                let xd = if fm == MType::F32 { self.b.op1(Op::Unary { op: UnaryOp::Fpromote, a: x }, MType::F64) } else { x };
                let tr = self.b.op1(Op::Unary { op: UnaryOp::Ftrunc, a: xd }, MType::F64);
                let exact = self.b.op1(Op::Fcmp { cond: FloatCC::Eq, a: tr, b: xd }, MType::I8);
                let (lo, hi) = b.range();
                let lof = self.b.fconst(MType::F64, lo as f64);
                // 上界用"小于 hi+1"判断，免得 hi 不能精确表示。
                let hif = self.b.fconst(MType::F64, (hi as f64) + 1.0);
                let ge = self.b.op1(Op::Fcmp { cond: FloatCC::Ge, a: xd, b: lof }, MType::I8);
                let lt = self.b.op1(Op::Fcmp { cond: FloatCC::Lt, a: xd, b: hif }, MType::I8);
                let a1 = self.b.bin(BinaryOp::Band, exact, ge);
                let ok = self.b.bin(BinaryOp::Band, a1, lt);
                self.b.brif(ok, okb, &[], bad, &[]);
                self.b.switch_to(okb);
                let op = if b.signed() { ConvertOp::Ftos } else { ConvertOp::Ftou };
                let y = self.b.conv(op, tm, xd);
                let pa = self.b.padd(res, p as i64);
                self.b.store(y, pa, 0);
                self.b.jump(end, &[]);
            }
            (Ty::Int(a), Ty::Float(_)) => {
                // 转过去再转回来不变，才算能精确表示。
                let op = if a.signed() { ConvertOp::Stof } else { ConvertOp::Utof };
                let y = self.b.conv(op, tm, x);
                let back_op = if a.signed() { ConvertOp::Ftos } else { ConvertOp::Ftou };
                let fm = self.b.ty(x).unwrap_or(MType::I64);
                // 先确认在整数范围内，免得 ftos 断线。
                let (alo, ahi) = a.range();
                let yd = if tm == MType::F32 { self.b.op1(Op::Unary { op: UnaryOp::Fpromote, a: y }, MType::F64) } else { y };
                let lof = self.b.fconst(MType::F64, alo as f64);
                let hif = self.b.fconst(MType::F64, ahi as f64);
                let ge = self.b.op1(Op::Fcmp { cond: FloatCC::Ge, a: yd, b: lof }, MType::I8);
                let lt = self.b.op1(Op::Fcmp { cond: FloatCC::Lt, a: yd, b: hif }, MType::I8);
                let inr = self.b.bin(BinaryOp::Band, ge, lt);
                let chk = self.b.blk("check_back");
                self.b.brif(inr, chk, &[], bad, &[]);
                self.b.switch_to(chk);
                let back = self.b.conv(back_op, fm, yd);
                let same = self.b.icmp(IntCC::Eq, back, x);
                let store = self.b.blk("exact");
                self.b.brif(same, store, &[], bad, &[]);
                self.b.switch_to(store);
                let pa = self.b.padd(res, p as i64);
                self.b.store(y, pa, 0);
                self.b.jump(end, &[]);
                self.b.switch_to(okb);
                self.b.jump(end, &[]);
            }
            (Ty::Float(_), Ty::Float(FloatK::F32)) => {
                let fm = self.b.ty(x).unwrap_or(MType::F64);
                let y = if fm == MType::F64 { self.b.op1(Op::Unary { op: UnaryOp::Fdemote, a: x }, MType::F32) } else { x };
                let back = self.b.op1(Op::Unary { op: UnaryOp::Fpromote, a: y }, MType::F64);
                let xd = if fm == MType::F32 { back } else { x };
                let same = self.b.op1(Op::Fcmp { cond: FloatCC::Eq, a: back, b: xd }, MType::I8);
                let nan = self.b.op1(Op::Fcmp { cond: FloatCC::Ne, a: xd, b: xd }, MType::I8);
                let ok = self.b.bin(BinaryOp::Bor, same, nan);
                self.b.brif(ok, okb, &[], bad, &[]);
                self.b.switch_to(okb);
                let pa = self.b.padd(res, p as i64);
                self.b.store(y, pa, 0);
                self.b.jump(end, &[]);
            }
            _ => {
                let pa = self.b.padd(res, p as i64);
                let y = self.widen(x, &f, &t);
                self.b.store(y, pa, 0);
                self.b.jump(end, &[]);
                self.b.switch_to(okb);
                self.b.jump(end, &[]);
            }
        }
        self.b.switch_to(bad);
        let one = self.b.i32(1);
        self.b.store(one, res, 0);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
        V::fresh(Val::M(res))
    }

    // ------------------------------------------------------------ 内置方法

    fn builtin(&mut self, base: &Expr, n: &str, args: &[Arg], ty: &Ty, pos: Pos) -> V {
        let bt = self.ty_of(base);
        let st = self.cx.tys.strip(&bt);
        let a0 = args.first().map(|a| &a.value);
        match &st {
            Ty::List(et) => {
                let et = (**et).clone();
                // `insert(index:, item:)`、`fold(start:, f:)` 有两个参数，按名字找。
                let two = |a: &str, b: &str| {
                    let names = [(a.to_string(), Ty::Unknown), (b.to_string(), Ty::Unknown)];
                    (arg_for(args, &names, 0), arg_for(args, &names, 1))
                };
                let (a0, item) = match n {
                    "insert" => two("index", "item"),
                    "fold" => two("start", "f"),
                    _ => (a0, None),
                };
                self.list_method(base, &et, n, a0, item, ty, pos)
            }
            Ty::Str | Ty::Bytes => {
                let v = self.expr(base);
                let (p, l) = self.str_parts(v.v);
                match n {
                    "len" => V::fresh(Val::S(l)),
                    "is_empty" => {
                        let z = self.b.i64(0);
                        V::fresh(Val::S(self.b.icmp(IntCC::Eq, l, z)))
                    }
                    "bytes" => V::tmp(v.v),
                    "get" | "slice" | "find" | "list" if st == Ty::Bytes => self.bytes_method(v, (p, l), n, args, ty),
                    "chars" => {
                        let o = self.owner();
                        V::fresh(Val::S(self.call_rt("x.rt.str_chars", &[o, p, l], &[MType::Ptr])[0]))
                    }
                    "split" | "contains" | "starts_with" | "ends_with" => {
                        let Some(a) = a0 else { return self.dummy(ty) };
                        let av = self.expr_to(a, &Ty::Str);
                        let (q, m) = self.str_parts(av.v);
                        match n {
                            "split" => {
                                let o = self.owner();
                                V::fresh(Val::S(self.call_rt("x.rt.str_split", &[o, p, l, q, m], &[MType::Ptr])[0]))
                            }
                            "contains" => {
                                let i = self.call_rt("x.rt.str_find", &[p, l, q, m], &[MType::I64])[0];
                                let z = self.b.i64(0);
                                V::fresh(Val::S(self.b.icmp(IntCC::Sge, i, z)))
                            }
                            _ => {
                                // 长度够，并且开头（结尾）的字节相同。
                                let enough = self.b.icmp(IntCC::Sge, l, m);
                                let (r, vs) = self.b.block("affix", &[MType::I8]);
                                let cmp = self.b.blk("affix_cmp");
                                self.b.brif(enough, cmp, &[], r, &[enough]);
                                self.b.switch_to(cmp);
                                let at = if n == "starts_with" {
                                    p
                                } else {
                                    let d = self.b.bin(BinaryOp::Isub, l, m);
                                    self.b.paddv(p, d)
                                };
                                let c = self.b.op1(Op::Memcmp { a: at, b: q, len: m }, MType::I32);
                                let z = self.b.i32(0);
                                let eq = self.b.icmp(IntCC::Eq, c, z);
                                self.b.jump(r, &[eq]);
                                self.b.switch_to(r);
                                V::fresh(Val::S(vs[0]))
                            }
                        }
                    }
                    "trim" | "upper" | "lower" => {
                        let name = format!("native.str_{n}");
                        self.cx.extern_(&name, &[MType::Ptr, MType::Ptr, MType::I64], &[MType::Ptr, MType::I64]);
                        let o = self.owner();
                        let r = self.b.call(&name, &[o, p, l], &[MType::Ptr, MType::I64]);
                        let s = self.b.slot(16, 8);
                        self.b.store(r[0], s, 0);
                        self.b.store(r[1], s, 8);
                        V::fresh(Val::M(s))
                    }
                    _ => self.unsupported(pos, &format!("String method `{n}`"), ty),
                }
            }
            Ty::Opt(_) | Ty::Res(..) => {
                let v = self.expr(base);
                let (ok, payload, _) = self.unwrap_parts(v, &st);
                match n {
                    "is_some" | "is_ok" => V::fresh(Val::S(ok)),
                    "is_none" | "is_err" => {
                        let z = self.b.i8(0);
                        V::fresh(Val::S(self.b.icmp(IntCC::Eq, ok, z)))
                    }
                    "unwrap_or" => {
                        let inner = self.inner_of(&st);
                        let Some(a) = a0 else { return self.dummy(ty) };
                        match self.repr(&inner) {
                            Repr::Scalar(m) => {
                                let (end, vs) = self.b.block("unwrapped", &[m]);
                                let dflt = self.b.blk("default");
                                let place;
                                if let Val::S(x) = payload {
                                    self.b.brif(ok, end, &[x], dflt, &[]);
                                }
                                self.b.switch_to(dflt);
                                let d = self.expr_to(a, &inner);
                                if let Val::S(y) = d.v {
                                    self.b.jump(end, &[y]);
                                }
                                place = v.place || d.place;
                                self.b.switch_to(end);
                                V { v: Val::S(vs[0]), place, fresh: v.fresh && d.fresh }
                            }
                            Repr::Mem => {
                                let i = self.cx.tys.info(&inner);
                                let s = self.b.slot(i.size(), i.align());
                                let end = self.b.blk("unwrapped");
                                let have = self.b.blk("have");
                                let dflt = self.b.blk("default");
                                self.b.brif(ok, have, &[], dflt, &[]);
                                self.b.switch_to(have);
                                self.store_val(s, payload, &inner);
                                self.b.jump(end, &[]);
                                self.b.switch_to(dflt);
                                let d = self.expr_to(a, &inner);
                                self.store_val(s, d.v, &inner);
                                self.b.jump(end, &[]);
                                self.b.switch_to(end);
                                V { v: Val::M(s), place: v.place || d.place, fresh: v.fresh && d.fresh }
                            }
                            Repr::Zero => V::z(),
                        }
                    }
                    "map" | "and_then" | "map_err" => self.wrap_map(v, &st, ok, payload, n, a0, ty, pos),
                    _ => self.unsupported(pos, &format!("method `{n}`"), ty),
                }
            }
            Ty::Map(k, v) => {
                let (k, v) = ((**k).clone(), (**v).clone());
                self.map_method(base, &k, &v, n, args, ty, pos)
            }
            Ty::Int(k) => self.int_method(base, *k, n, a0, ty, pos),
            _ => self.unsupported(pos, &format!("method `{n}`"), ty),
        }
    }

    /// `Option`、`Result` 的 `map`、`and_then`、`map_err`：只对一边执行 lambda，另一边照原样。
    #[allow(clippy::too_many_arguments)]
    fn wrap_map(&mut self, v: V, st: &Ty, ok: Value, payload: Val, n: &str, a0: Option<&Expr>, ty: &Ty, pos: Pos) -> V {
        let Some(ExprKind::Lambda { params, body }) = a0.map(|a| &a.kind) else {
            return self.unsupported(pos, &format!("the argument of `{n}` must be a lambda"), ty);
        };
        let lam = Some((params.as_slice(), body.as_ref()));
        let (good, bad) = match st {
            Ty::Res(t, e) => ((**t).clone(), Some((**e).clone())),
            _ => (self.inner_of(st), None),
        };
        // 结果里两边的类型；成功的标记 `some` 是 1，`ok` 是 0。
        let (new_good, new_bad) = match ty {
            Ty::Res(t, e) => ((**t).clone(), Some((**e).clone())),
            _ => (self.inner_of(ty), None),
        };
        let good_tag = i128::from(bad.is_none());
        let fail = if bad.is_some() { self.payload_err(v, st) } else { Val::Z };
        let i = self.cx.tys.info(ty);
        let out = self.b.slot(i.size(), i.align());
        let (yes, no, end) = (self.b.blk("has_value"), self.b.blk("no_value"), self.b.blk("mapped"));
        self.b.brif(ok, yes, &[], no, &[]);
        self.b.switch_to(yes);
        let item = V { v: payload, place: v.place, fresh: v.fresh };
        let r = match n {
            "and_then" => {
                let r = self.apply(lam, &[(&good, item)], ty);
                self.owned(r, ty)
            }
            "map" => {
                let r = self.apply(lam, &[(&good, item)], &new_good);
                let r = self.owned(r, &new_good);
                self.make_tagged(ty, good_tag, &[(r, new_good)])
            }
            _ => {
                let r = self.owned(item, &good);
                self.make_tagged(ty, good_tag, &[(r, good)])
            }
        };
        self.store_val(out, r, ty);
        self.b.jump(end, &[]);
        self.b.switch_to(no);
        let r = match (&bad, new_bad) {
            (Some(e), Some(ne)) => {
                let item = V { v: fail, place: v.place, fresh: v.fresh };
                let r = if n == "map_err" {
                    let r = self.apply(lam, &[(e, item)], &ne);
                    self.owned(r, &ne)
                } else {
                    self.owned(item, e)
                };
                self.make_tagged(ty, 1, &[(r, ne)])
            }
            _ => self.make_tagged(ty, 0, &[]),
        };
        self.store_val(out, r, ty);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
        V::fresh(self.load_val(out, ty))
    }

    /// `Map` 的方法（types.md 附录 A）；布局和支撑函数见 xir.md 3.6、rt.xir。
    #[allow(clippy::too_many_arguments)]
    fn map_method(&mut self, base: &Expr, k: &Ty, v: &Ty, n: &str, args: &[Arg], ty: &Ty, pos: Pos) -> V {
        if n == "update" {
            return self.map_update(base, k, v, args, pos);
        }
        let params = [("key".to_string(), k.clone()), ("value".to_string(), v.clone())];
        let params = if n == "insert" { &params[..] } else { &params[..1] };
        if matches!(n, "insert" | "remove" | "clear") {
            let a = self.written_place(base);
            return self.map_mutate(base, k, v, n, [arg_for(args, params, 0), arg_for(args, params, 1)], ty, a.as_ref().map(|a| (a, place_text(base))), pos);
        }
        let mv = self.expr(base);
        let mv = self.steady(mv, base, &Ty::Map(Box::new(k.clone()), Box::new(v.clone())), |me| me.changed_by(args.iter().map(|a| &a.value)));
        let Val::S(hdr) = mv.v else { return self.dummy(ty) };
        match n {
            "len" => V::fresh(Val::S(self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0])),
            "is_empty" => {
                let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let z = self.b.i64(0);
                V::fresh(Val::S(self.b.icmp(IntCC::Eq, len, z)))
            }
            "get" | "contains" => {
                let Some(a) = arg_for(args, params, 0) else { return self.dummy(ty) };
                let key = self.expr_to(a, k);
                let key = self.to_mem(key.v, k);
                let m = self.map_parts(k, v);
                let eq = self.map_eq(k);
                let i = self.call_rt("x.rt.map_find", &[hdr, key, m.size, eq, m.hash], &[MType::I64])[0];
                let z = self.b.i64(0);
                let has = self.b.icmp(IntCC::Sge, i, z);
                if n == "contains" {
                    return V::fresh(Val::S(has));
                }
                let res = self.map_some(ty, has, |me| {
                    let data = me.b.load(MType::Ptr, hdr, 0);
                    let off = me.b.bin(BinaryOp::Imul, i, m.size);
                    let a = me.b.paddv(data, off);
                    me.b.padd(a, m.value as i64)
                }, v);
                V { v: Val::M(res), place: mv.place, fresh: false }
            }
            // 键不变，所以不用再查有没有。
            "map_values" => {
                let Ty::Map(_, u) = self.cx.tys.strip(ty) else { return self.dummy(ty) };
                let lam = args.first().and_then(|a| match &a.value.kind {
                    ExprKind::Lambda { params, body } => Some((params.as_slice(), body.as_ref())),
                    _ => None,
                });
                if lam.is_none() {
                    return self.unsupported(pos, "the argument of `map_values` must be a lambda", ty);
                }
                let (from, to) = (self.map_parts(k, v), self.map_parts(k, &u));
                let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let owner = self.owner();
                let out = self.b.slot(8, 8);
                // 位置在循环里会再用到，先清空。
                let null = self.b.null();
                self.b.store(null, out, 0);
                self.each(len, |me, i| {
                    let p = me.item_at(hdr, i, from.size);
                    let key = me.load_val(p, k);
                    let key = me.owned(V { v: key, place: mv.place, fresh: false }, k);
                    let a = me.b.padd(p, from.value as i64);
                    let x = me.load_val(a, v);
                    let x = me.apply(lam, &[(v, V { v: x, place: mv.place, fresh: false })], &u);
                    let x = me.owned(x, &u);
                    let d = me.call_rt("x.rt.map_slot", &[owner, out, to.size, to.align, to.hash], &[MType::Ptr])[0];
                    me.store_val(d, key, k);
                    let a = me.b.padd(d, to.value as i64);
                    me.store_val(a, x, &u);
                    let map = me.b.load(MType::Ptr, out, 0);
                    me.call_rt("x.rt.map_added", &[map, to.size, to.hash], &[]);
                });
                V::fresh(Val::S(self.b.load(MType::Ptr, out, 0)))
            }
            // keys、values：按插入的顺序另做一个列表。
            _ => {
                let et = if n == "keys" { k } else { v };
                let ei = self.cx.tys.info(et);
                let m = self.map_parts(k, v);
                let at = if n == "keys" { 0 } else { m.value };
                let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let owner = self.owner();
                let sz = self.b.i64(i128::from(ei.size()));
                let al = self.b.i64(i128::from(ei.align()));
                let out = self.call_rt("x.rt.list_new", &[owner, len, sz, al], &[MType::Ptr])[0];
                self.each(len, |me, i| {
                    let data = me.b.load(MType::Ptr, hdr, 0);
                    let off = me.b.bin(BinaryOp::Imul, i, m.size);
                    let a = me.b.paddv(data, off);
                    let a = me.b.padd(a, at as i64);
                    let x = me.load_val(a, et);
                    let x = me.owned(V { v: x, place: true, fresh: false }, et);
                    let od = me.b.load(MType::Ptr, out, 0);
                    let off = me.b.bin(BinaryOp::Imul, i, sz);
                    let d = me.b.paddv(od, off);
                    me.store_val(d, x, et);
                });
                V::fresh(Val::S(out))
            }
        }
    }

    /// `has` 为真时是 `some(at 处的值)`，否则是 `none`。返回放结果的地址。
    /// `Bytes` 的 `get`、`slice`、`find`、`list`。
    fn bytes_method(&mut self, v: V, (p, l): (Value, Value), n: &str, args: &[Arg], ty: &Ty) -> V {
        let int = Ty::Int(IntK::I64);
        let zero = self.b.i64(0);
        match n {
            "get" => {
                let Some(a) = args.first() else { return self.dummy(ty) };
                let Val::S(i) = self.expr_to(&a.value, &int).v else { return self.dummy(ty) };
                let (ge, lt) = (self.b.icmp(IntCC::Sge, i, zero), self.b.icmp(IntCC::Slt, i, l));
                let has = self.b.bin(BinaryOp::Band, ge, lt);
                V::fresh(Val::M(self.map_some(ty, has, |me| me.b.paddv(p, i), &Ty::Int(IntK::U8))))
            }
            // 内容不可变，所以取一段不用复制。
            "slice" => {
                let params = [("start".to_string(), Ty::Unknown), ("end".to_string(), Ty::Unknown)];
                let mut at = [zero, l];
                for (k, x) in at.iter_mut().enumerate() {
                    let Some(a) = arg_for(args, &params, k) else { return self.dummy(ty) };
                    let Val::S(i) = self.expr_to(a, &int).v else { return self.dummy(ty) };
                    // 超出范围的部分忽略。
                    let low = self.b.icmp(IntCC::Slt, i, zero);
                    let i = self.b.select(low, zero, i);
                    let high = self.b.icmp(IntCC::Sgt, i, l);
                    *x = self.b.select(high, l, i);
                }
                let [from, to] = at;
                let none = self.b.icmp(IntCC::Slt, to, from);
                let to = self.b.select(none, from, to);
                let s = self.b.slot(16, 8);
                let (q, m) = (self.b.paddv(p, from), self.b.bin(BinaryOp::Isub, to, from));
                self.b.store(q, s, 0);
                self.b.store(m, s, 8);
                V { v: Val::M(s), place: v.place, fresh: false }
            }
            "find" => {
                let Some(a) = args.first() else { return self.dummy(ty) };
                let av = self.expr_to(&a.value, &Ty::Bytes);
                let (q, m) = self.str_parts(av.v);
                let i = self.call_rt("x.rt.str_find", &[p, l, q, m], &[MType::I64])[0];
                let at = self.b.slot(8, 8);
                self.b.store(i, at, 0);
                let has = self.b.icmp(IntCC::Sge, i, zero);
                V::fresh(Val::M(self.map_some(ty, has, |_| at, &int)))
            }
            _ => {
                let owner = self.owner();
                let one = self.b.i64(1);
                let h = self.call_rt("x.rt.list_new", &[owner, l, one, one], &[MType::Ptr])[0];
                let data = self.b.load(MType::Ptr, h, 0);
                self.b.memcpyv(data, p, l);
                V::fresh(Val::S(h))
            }
        }
    }

    fn map_some(&mut self, ty: &Ty, has: Value, at: impl FnOnce(&mut Self) -> Value, v: &Ty) -> Value {
        let oi = self.cx.tys.info(ty);
        let res = self.b.slot(oi.size(), oi.align());
        let have = self.b.blk("has_key");
        let end = self.b.blk("got");
        self.b.brif(has, have, &[], end, &[]);
        self.b.switch_to(have);
        let a = at(self);
        let one = self.b.i32(1);
        self.b.store(one, res, 0);
        let p = self.payload_off(ty);
        let pa = self.part_put(res, p, self.own, v);
        let vs = self.size(v);
        self.b.memcpy(pa, a, vs);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
        res
    }

    /// 修改映射的方法。先求参数，再算位置：参数里的调用可能让映射换了存放的地方。
    #[allow(clippy::too_many_arguments)]
    fn map_mutate(&mut self, base: &Expr, k: &Ty, v: &Ty, n: &str, args: [Option<&Expr>; 2], ty: &Ty, written: Option<(&Type, String)>, pos: Pos) -> V {
        if n == "clear" {
            let Some(p) = self.place(base) else { return self.unsupported(pos, "changing a map that is not in a variable", ty) };
            let hdr = self.b.load(MType::Ptr, p.addr, 0);
            let m = self.map_parts(k, v);
            self.drop_items(p, &m.pair);
            self.call_rt("x.rt.map_clear", &[hdr, m.size], &[]);
            return V::z();
        }
        let Some(ka) = args[0] else { return self.dummy(ty) };
        let at = self.indexes(base);
        let key = self.expr_to(ka, k);
        let key = self.steady(key, ka, k, |me| me.changed_by(args[1]));
        let dest = self.outer_local(base).map(|b| self.level_own(b.level));
        let value = match args[1] {
            Some(a) if n == "insert" => Some(self.towards(dest, a, v)),
            _ => None,
        };
        let Some(p) = self.place_at(base, &mut at.into_iter()) else { return self.unsupported(pos, "changing a map that is not in a variable", ty) };
        if let (Some((a, what)), Some(value)) = (&written, &value) {
            self.check_written(key.v, k, arg_of(Some(a), "Map", 0), &format!("the key put into `{what}`"));
            self.check_written(value.v, v, arg_of(Some(a), "Map", 1), &format!("the value put into `{what}`"));
        }
        if let (Some(value), Some(a)) = (value, args[1]) {
            self.note_part(base, a, value, v);
            self.map_put(base, p, key, value, k, v, dest.is_some());
            return V::z();
        }
        let hdr = self.b.load(MType::Ptr, p.addr, 0);
        let (m, i, has) = self.map_lookup(hdr, key, k, v);
        let res = self.map_some(ty, has, |me| {
            let data = me.b.load(MType::Ptr, hdr, 0);
            let off = me.b.bin(BinaryOp::Imul, i, m.size);
            let a = me.b.paddv(data, off);
            me.b.padd(a, m.value as i64)
        }, v);
        let cut = self.b.blk("cut");
        let end = self.b.blk("removed");
        self.b.brif(has, cut, &[], end, &[]);
        self.b.switch_to(cut);
        // 取出来的值这次调用里还能读，见 rounds.rs。
        let data = self.b.load(MType::Ptr, hdr, 0);
        let off = self.b.bin(BinaryOp::Imul, i, m.size);
        let a = self.b.paddv(data, off);
        self.drop_at(p.own, a, &m.pair);
        self.call_rt("x.rt.map_cut", &[hdr, i, m.size, m.hash], &[]);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
        V::fresh(Val::M(res))
    }

    fn map_lookup(&mut self, hdr: Value, key: V, k: &Ty, v: &Ty) -> (crate::helpers::MapParts, Value, Value) {
        let kp = self.to_mem(key.v, k);
        let m = self.map_parts(k, v);
        let eq = self.map_eq(k);
        let i = self.call_rt("x.rt.map_find", &[hdr, kp, m.size, eq, m.hash], &[MType::I64])[0];
        let z = self.b.i64(0);
        let has = self.b.icmp(IntCC::Sge, i, z);
        (m, i, has)
    }

    fn map_at(&mut self, hdr: Value, key: V, k: &Ty, v: &Ty, pos: Pos) -> Value {
        let was = self.mark(pos);
        let (m, i, has) = self.map_lookup(hdr, key, k, v);
        let good = self.b.blk("found");
        let bad = self.b.blk("missing");
        self.b.brif(has, good, &[], bad, &[]);
        self.b.switch_to(bad);
        self.fail_text("the map has no such key");
        self.b.switch_to(good);
        self.b.at = was;
        let a = self.item_at(hdr, i, m.size);
        self.b.padd(a, m.value as i64)
    }

    /// 整项赋值、insert 和 update 共用。换值时保留原来的键和插入顺序。
    #[allow(clippy::too_many_arguments)]
    pub fn map_put(&mut self, base: &Expr, p: PlaceV, key: V, value: V, k: &Ty, v: &Ty, built: bool) {
        let hdr = self.b.load(MType::Ptr, p.addr, 0);
        let (m, i, has) = self.map_lookup(hdr, key, k, v);
        // insert：键已经在时只换值，位置不变。
        let o = self.own_value(p.own);
        let val = if built { value.v } else { self.placed(p.own, value, v) };
        let old = self.b.blk("replace");
        let new = self.b.blk("add");
        let end = self.b.blk("inserted");
        self.b.brif(has, old, &[], new, &[]);
        self.b.switch_to(old);
        let data = self.b.load(MType::Ptr, hdr, 0);
        let off = self.b.bin(BinaryOp::Imul, i, m.size);
        let a = self.b.paddv(data, off);
        let a = self.b.padd(a, m.value as i64);
        self.free_item(base, a, v);
        self.drop_at(p.own, a, v);
        self.store_val(a, val, v);
        self.b.jump(end, &[]);
        self.b.switch_to(new);
        let kv = self.placed(p.own, key, k);
        let a = self.growing(p, |me| me.call_rt("x.rt.map_slot", &[o, p.addr, m.size, m.align, m.hash], &[MType::Ptr])[0]);
        self.store_val(a, kv, k);
        let va = self.b.padd(a, m.value as i64);
        self.store_val(va, val, v);
        let hdr = self.b.load(MType::Ptr, p.addr, 0);
        self.call_rt("x.rt.map_added", &[hdr, m.size, m.hash], &[]);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
    }

    fn map_update(&mut self, base: &Expr, k: &Ty, v: &Ty, args: &[Arg], pos: Pos) -> V {
        let params = [("key".into(), k.clone()), ("start".into(), v.clone()), ("f".into(), Ty::Unit)];
        let arg = |i| arg_for(args, &params, i).expect("checked update arguments");
        let mut f = arg(2);
        while let ExprKind::Paren(x) = &f.kind {
            f = x;
        }
        let ExprKind::Lambda { params, body } = &f.kind else {
            return self.unsupported(pos, "update needs a lambda", &Ty::Unit);
        };
        let at = self.indexes(base);
        let key = self.expr_to(arg(0), k);
        let key = self.steady(key, arg(0), k, |me| me.changed_by([arg(1), body]));
        let start = self.expr_to(arg(1), v);
        let start = self.steady(start, arg(1), v, |me| me.changed_by([body.as_ref()]));
        let Some(p) = self.place_at(base, &mut at.clone().into_iter()) else { return V::z() };
        let hdr = self.b.load(MType::Ptr, p.addr, 0);
        let (m, i, has) = self.map_lookup(hdr, key, k, v);
        let input = self.b.slot(8, 8);
        let default = self.to_mem(start.v, v);
        self.b.store(default, input, 0);
        let found = self.b.blk("present");
        let ready = self.b.blk("update");
        self.b.brif(has, found, &[], ready, &[]);
        self.b.switch_to(found);
        let pair = self.item_at(hdr, i, m.size);
        let addr = self.b.padd(pair, m.value as i64);
        self.b.store(addr, input, 0);
        self.b.jump(ready, &[]);
        self.b.switch_to(ready);
        // 未修改接收者时只借用；否则先保留旧值再执行 f。
        let a = self.b.load(MType::Ptr, input, 0);
        let old = V { v: self.load_val(a, v), place: true, fresh: false };
        let old = self.steady(old, base, v, |me| me.changed_by([body.as_ref()]));
        let result = self.apply(Some((params, body)), &[(v, V::tmp(old.v))], v);
        let Some(p) = self.place_at(base, &mut at.into_iter()) else { return V::z() };
        if let Some(a) = self.written_place(base) {
            let what = place_text(base);
            self.check_written(key.v, k, arg_of(Some(&a), "Map", 0), &format!("the key put into `{what}`"));
            self.check_written(result.v, v, arg_of(Some(&a), "Map", 1), &format!("the value put into `{what}`"));
        }
        self.note_part(base, body, result, v);
        self.map_put(base, p, key, result, k, v, false);
        V::z()
    }

    #[allow(clippy::too_many_arguments)]
    fn list_method(&mut self, base: &Expr, et: &Ty, n: &str, a0: Option<&Expr>, item: Option<&Expr>, ty: &Ty, pos: Pos) -> V {
        let ei = self.cx.tys.info(et);
        let es = ei.size();
        // 会修改列表的方法：在位置上就地修改。
        if matches!(n, "push" | "pop" | "insert" | "remove" | "clear") {
            let a = self.written_place(base);
            let what = place_text(base);
            let Some((r, addr)) = self.list_mutate(base, et, n, a0, item, ty, a.as_ref().map(|a| (a, what.as_str()))) else {
                return self.unsupported(pos, "changing a list that is not in a variable", ty);
            };
            let Some(a) = a else { return r };
            if let (Some(limit), true) = (refine_of(&a), self.b.live()) {
                // 改完以后看长度还在不在范围里。
                let only = Type { terms: vec![TypeTerm { args: Vec::new(), refine: Some(limit.clone()), ..a.terms[0].clone() }], pos: a.pos };
                let h = self.b.load(MType::Ptr, addr, 0);
                self.check_written(Val::S(h), &Ty::List(Box::new(et.clone())), Some(&only), &format!("`{what}`"));
            }
            return r;
        }
        if let ("len", Some(s)) = (n, self.chars_of(base)) {
            // 只数个数，不用做成列表。
            let v = self.expr(s);
            let (p, l) = self.str_parts(v.v);
            return V::fresh(Val::S(self.call_rt("x.rt.str_count", &[p, l], &[MType::I64])[0]));
        }
        let lv = self.expr(base);
        let lv = self.steady(lv, base, &Ty::List(Box::new(et.clone())), |me| me.changed_by([a0, item].into_iter().flatten()));
        let Val::S(hdr) = lv.v else { return self.dummy(ty) };
        let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
        match n {
            "len" => V::fresh(Val::S(len)),
            "is_empty" => {
                let z = self.b.i64(0);
                V::fresh(Val::S(self.b.icmp(IntCC::Eq, len, z)))
            }
            "get" | "first" | "last" => {
                let i = match n {
                    "first" => self.b.i64(0),
                    "last" => {
                        let one = self.b.i64(1);
                        self.b.bin(BinaryOp::Isub, len, one)
                    }
                    _ => match a0.map(|a| self.expr(a).v) {
                        Some(Val::S(i)) => i,
                        _ => self.b.i64(0),
                    },
                };
                let oi = self.cx.tys.info(ty);
                let res = self.b.slot(oi.size(), oi.align());
                let z = self.b.i64(0);
                let ge = self.b.icmp(IntCC::Sge, i, z);
                let lt = self.b.icmp(IntCC::Slt, i, len);
                let inr = self.b.bin(BinaryOp::Band, ge, lt);
                let have = self.b.blk("in_range");
                let end = self.b.blk("got");
                self.b.brif(inr, have, &[], end, &[]);
                self.b.switch_to(have);
                let data = self.b.load(MType::Ptr, hdr, 0);
                let esv = self.b.i64(i128::from(es));
                let off = self.b.bin(BinaryOp::Imul, i, esv);
                let ea = self.b.paddv(data, off);
                let one = self.b.i32(1);
                self.b.store(one, res, 0);
                let p = self.payload_off(ty);
                let pa = self.part_put(res, p, self.own, et);
                self.b.memcpy(pa, ea, es);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
                V { v: Val::M(res), place: lv.place, fresh: false }
            }
            "contains" => {
                let Some(a) = a0 else { return self.dummy(ty) };
                let item = self.expr_to(a, et);
                let item = self.settle(item, et);
                self.list_loop(hdr, len, et, |me, ev| me.equal(ev, item, et), true)
            }
            "any" | "all" => {
                let Some(ExprKind::Lambda { params, body }) = a0.map(|a| &a.kind) else { return self.unsupported(pos, "the argument of any / all must be a lambda", ty) };
                let pn = params.first().map(|p| p.name.clone()).unwrap_or_default();
                let place = lv.place;
                self.list_loop(
                    hdr,
                    len,
                    et,
                    |me, ev| {
                        me.push();
                        me.bind_const(&pn, et, V { v: ev, place, fresh: false });
                        let c = me.cond(body);
                        me.pop();
                        if n == "all" {
                            let z = me.b.i8(0);
                            me.b.icmp(IntCC::Eq, c, z)
                        } else {
                            c
                        }
                    },
                    n == "any",
                )
            }
            "map" | "filter" | "reversed" => {
                let rt = match self.cx.tys.strip(ty) {
                    Ty::List(x) => (*x).clone(),
                    _ => et.clone(),
                };
                let ri = self.cx.tys.info(&rt);
                let owner = self.owner();
                let sz = self.b.i64(i128::from(ri.size()));
                let al = self.b.i64(i128::from(ri.align()));
                // 结果列表放在一个位置里，逐个 push。
                let out = self.b.slot(8, 8);
                if n != "filter" {
                    let h = self.call_rt("x.rt.list_new", &[owner, len, sz, al], &[MType::Ptr])[0];
                    self.b.store(h, out, 0);
                }
                let lam = match a0.map(|a| &a.kind) {
                    Some(ExprKind::Lambda { params, body }) => Some((params.first().map(|p| p.name.clone()).unwrap_or_default(), body.as_ref())),
                    _ => None,
                };
                if n != "reversed" && lam.is_none() {
                    return self.unsupported(pos, "the argument of map / filter must be a lambda", ty);
                }
                let place = lv.place;
                let head = self.b.blk("each");
                let body_b = self.b.blk("item");
                let exit = self.b.blk("done");
                let ia_l = self.storage(&Ty::Int(IntK::I64));
                let iaddr = self.local_addr(&ia_l).expect("it has an address");
                let z = self.b.i64(0);
                self.b.store(z, iaddr, 0);
                self.b.jump(head, &[]);
                self.b.switch_to(head);
                let iaddr = self.local_addr(&ia_l).expect("it has an address");
                let i = self.b.load(MType::I64, iaddr, 0);
                let c = self.b.icmp(IntCC::Slt, i, len);
                self.b.brif(c, body_b, &[], exit, &[]);
                self.b.switch_to(body_b);
                let data = self.b.load(MType::Ptr, hdr, 0);
                let esv = self.b.i64(i128::from(es));
                let off = self.b.bin(BinaryOp::Imul, i, esv);
                let ea = self.b.paddv(data, off);
                let ev = self.load_val(ea, et);
                match n {
                    "map" => {
                        let (pn, body) = lam.expect("checked just before");
                        self.push();
                        self.bind_const(&pn, et, V { v: ev, place, fresh: false });
                        let r = self.expr_to(body, &rt);
                        let r = self.owned(r, &rt);
                        self.pop();
                        let h = self.b.load(MType::Ptr, out, 0);
                        let d = self.b.load(MType::Ptr, h, 0);
                        let iaddr = self.local_addr(&ia_l).expect("it has an address");
                        let i = self.b.load(MType::I64, iaddr, 0);
                        let rsv = self.b.i64(i128::from(ri.size()));
                        let o = self.b.bin(BinaryOp::Imul, i, rsv);
                        let da = self.b.paddv(d, o);
                        self.store_val(da, r, &rt);
                    }
                    "filter" => {
                        let (pn, body) = lam.expect("checked just before");
                        self.push();
                        self.bind_const(&pn, et, V { v: ev, place, fresh: false });
                        let keep = self.cond(body);
                        self.pop();
                        let yes = self.b.blk("keep");
                        let next = self.b.blk("skip");
                        self.b.brif(keep, yes, &[], next, &[]);
                        self.b.switch_to(yes);
                        let owner = self.owner();
                        let slot = self.call_rt("x.rt.list_push", &[owner, out, sz, al], &[MType::Ptr])[0];
                        let iaddr = self.local_addr(&ia_l).expect("it has an address");
                        let i = self.b.load(MType::I64, iaddr, 0);
                        let data = self.b.load(MType::Ptr, hdr, 0);
                        let esv = self.b.i64(i128::from(es));
                        let off = self.b.bin(BinaryOp::Imul, i, esv);
                        let ea = self.b.paddv(data, off);
                        let ev = self.load_val(ea, et);
                        let ev = self.owned(V { v: ev, place: true, fresh: false }, et);
                        self.store_val(slot, ev, et);
                        self.b.jump(next, &[]);
                        self.b.switch_to(next);
                    }
                    _ => {
                        // reversed：第 i 个放到 len-1-i。
                        let ev = self.owned(V { v: ev, place: true, fresh: false }, et);
                        let h = self.b.load(MType::Ptr, out, 0);
                        let d = self.b.load(MType::Ptr, h, 0);
                        let one = self.b.i64(1);
                        let last = self.b.bin(BinaryOp::Isub, len, one);
                        let iaddr = self.local_addr(&ia_l).expect("it has an address");
                        let i = self.b.load(MType::I64, iaddr, 0);
                        let j = self.b.bin(BinaryOp::Isub, last, i);
                        let esv = self.b.i64(i128::from(es));
                        let o = self.b.bin(BinaryOp::Imul, j, esv);
                        let da = self.b.paddv(d, o);
                        self.store_val(da, ev, et);
                    }
                }
                let iaddr = self.local_addr(&ia_l).expect("it has an address");
                let i = self.b.load(MType::I64, iaddr, 0);
                let one = self.b.i64(1);
                let i2 = self.b.bin(BinaryOp::Iadd, i, one);
                self.b.store(i2, iaddr, 0);
                self.b.jump(head, &[]);
                self.b.switch_to(exit);
                V::fresh(Val::S(self.b.load(MType::Ptr, out, 0)))
            }
            // 另做一份再就地排序。
            "sorted" => {
                let v = self.owned(lv, ty);
                let Val::S(h) = v else { return self.dummy(ty) };
                let f = self.helper_lt(et);
                let lt = self.b.func_addr(&f);
                let owner = self.owner();
                let sz = self.b.i64(i128::from(es));
                let al = self.b.i64(i128::from(ei.align()));
                self.call_rt("x.rt.list_sort", &[owner, h, sz, al, lt], &[]);
                V::fresh(Val::S(h))
            }
            _ => self.list_more(lv, hdr, len, et, n, [a0, item], ty, pos),
        }
    }

    /// 第 `i` 项的地址。
    pub(crate) fn item_at(&mut self, hdr: Value, i: Value, size: Value) -> Value {
        let data = self.b.load(MType::Ptr, hdr, 0);
        let off = self.b.bin(BinaryOp::Imul, i, size);
        self.b.paddv(data, off)
    }

    /// 列表从 `from` 起的 `m` 项，另做一个列表。
    pub(crate) fn part(&mut self, hdr: Value, from: Value, m: Value, et: &Ty) -> Value {
        let i = self.cx.tys.info(et);
        let (es, al) = (self.b.i64(i128::from(i.size())), self.b.i64(i128::from(i.align())));
        let owner = self.owner();
        let out = self.call_rt("x.rt.list_new", &[owner, m, es, al], &[MType::Ptr])[0];
        self.each(m, |me, i| {
            let j = me.b.bin(BinaryOp::Iadd, from, i);
            let a = me.item_at(hdr, j, es);
            let v = me.load_val(a, et);
            let v = me.owned(V::tmp(v), et);
            let d = me.item_at(out, i, es);
            me.store_val(d, v, et);
        });
        out
    }

    /// 对一项执行 lambda，得到类型是 `want` 的值。
    fn apply(&mut self, lam: Option<(&[Ident], &Expr)>, items: &[(&Ty, V)], want: &Ty) -> V {
        let Some((params, body)) = lam else { return self.dummy(want) };
        self.push();
        for (p, (t, v)) in params.iter().zip(items) {
            self.bind_const(&p.name, t, *v);
        }
        let r = self.expr_to(body, want);
        self.pop();
        r
    }

    /// `List` 上由遍历组成的方法（types.md 附录 A）。lambda 里没有等待点，所以循环里的值不用放进帧。
    #[allow(clippy::too_many_arguments)]
    fn list_more(&mut self, lv: V, hdr: Value, len: Value, et: &Ty, n: &str, args: [Option<&Expr>; 2], ty: &Ty, pos: Pos) -> V {
        let int = Ty::Int(IntK::I64);
        let ei = self.cx.tys.info(et);
        let (es, al) = (self.b.i64(i128::from(ei.size())), self.b.i64(i128::from(ei.align())));
        let (zero, one) = (self.b.i64(0), self.b.i64(1));
        let (place, fresh) = (lv.place, lv.fresh);
        let lam = args.iter().flatten().find_map(|a| match &a.kind {
            ExprKind::Lambda { params, body } => Some((params.as_slice(), body.as_ref())),
            _ => None,
        });
        if lam.is_none() && !matches!(n, "take" | "skip" | "min" | "max" | "sum") {
            return self.unsupported(pos, &format!("the argument of `{n}` must be a lambda"), ty);
        }
        match n {
            "find" | "position" => {
                let i = self.seek(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let r = me.apply(lam, &[(et, V { v, place, fresh: false })], &Ty::Bool);
                    match r.v {
                        Val::S(c) => c,
                        _ => me.b.i8(0),
                    }
                });
                let has = self.b.icmp(IntCC::Sge, i, zero);
                if n == "find" {
                    let r = self.map_some(ty, has, |me| me.item_at(hdr, i, es), et);
                    return V { v: Val::M(r), place, fresh: false };
                }
                let at = self.b.slot(8, 8);
                self.b.store(i, at, 0);
                V::fresh(Val::M(self.map_some(ty, has, |_| at, &int)))
            }
            "count" => {
                let sum = self.b.slot(8, 8);
                self.b.store(zero, sum, 0);
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    if let Val::S(c) = me.apply(lam, &[(et, V { v, place, fresh: false })], &Ty::Bool).v {
                        let more = me.b.select(c, one, zero);
                        let s = me.b.load(MType::I64, sum, 0);
                        let s = me.b.bin(BinaryOp::Iadd, s, more);
                        me.b.store(s, sum, 0);
                    }
                });
                V::fresh(Val::S(self.b.load(MType::I64, sum, 0)))
            }
            "take" | "skip" => {
                let Some(a) = args[0] else { return self.dummy(ty) };
                let Val::S(k) = self.expr_to(a, &int).v else { return self.dummy(ty) };
                let low = self.b.icmp(IntCC::Slt, k, zero);
                let k = self.b.select(low, zero, k);
                let high = self.b.icmp(IntCC::Sgt, k, len);
                let k = self.b.select(high, len, k);
                let (from, m) = if n == "take" { (zero, k) } else { (k, self.b.bin(BinaryOp::Isub, len, k)) };
                let owner = self.owner();
                let out = self.call_rt("x.rt.list_new", &[owner, m, es, al], &[MType::Ptr])[0];
                self.each(m, |me, i| {
                    let j = me.b.bin(BinaryOp::Iadd, from, i);
                    let a = me.item_at(hdr, j, es);
                    let v = me.load_val(a, et);
                    let v = me.owned(V { v, place, fresh }, et);
                    let d = me.item_at(out, i, es);
                    me.store_val(d, v, et);
                });
                V::fresh(Val::S(out))
            }
            // 先把每一项的键和位置排好，再照着位置取。
            "sorted_by" => {
                let kt = lam.map_or(Ty::Unknown, |l| self.ty_of(l.1));
                let pair = self.cx.tys.info(&Ty::Anon(vec![("key".into(), kt.clone()), ("at".into(), int)]));
                let at = match &pair.shape {
                    Shape::Record(fs) => fs[1].inline() as i64,
                    _ => 0,
                };
                let (ps, pal) = (self.b.i64(i128::from(pair.size())), self.b.i64(i128::from(pair.align())));
                let owner = self.owner();
                let keys = self.call_rt("x.rt.list_new", &[owner, len, ps, pal], &[MType::Ptr])[0];
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let k = me.apply(lam, &[(et, V { v, place, fresh: false })], &kt);
                    let k = me.settle(k, &kt);
                    let d = me.item_at(keys, i, ps);
                    me.store_val(d, k, &kt);
                    me.b.store(i, d, at);
                });
                let f = self.helper_lt(&kt);
                let lt = self.b.func_addr(&f);
                self.call_rt("x.rt.list_sort", &[owner, keys, ps, pal, lt], &[]);
                let out = self.call_rt("x.rt.list_new", &[owner, len, es, al], &[MType::Ptr])[0];
                self.each(len, |me, i| {
                    let p = me.item_at(keys, i, ps);
                    let j = me.b.load(MType::I64, p, at);
                    let a = me.item_at(hdr, j, es);
                    let v = me.load_val(a, et);
                    let v = me.owned(V { v, place, fresh }, et);
                    let d = me.item_at(out, i, es);
                    me.store_val(d, v, et);
                });
                V::fresh(Val::S(out))
            }
            "min" | "max" | "min_by" | "max_by" => {
                let kt = lam.map_or(et.clone(), |l| self.ty_of(l.1));
                let st = self.cx.tys.strip(&kt);
                let ki = self.cx.tys.info(&kt);
                let (key, best) = (self.b.slot(ki.size(), ki.align()), self.b.slot(8, 8));
                self.b.store(zero, best, 0);
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let k = if lam.is_some() { me.apply(lam, &[(et, V { v, place, fresh: false })], &kt).v } else { v };
                    let (test, take, next) = (me.b.blk("compare"), me.b.blk("better"), me.b.blk("next"));
                    let first = me.b.icmp(IntCC::Eq, i, zero);
                    me.b.brif(first, take, &[], test, &[]);
                    me.b.switch_to(test);
                    let old = me.load_val(key, &kt);
                    let (x, y) = if n.starts_with("min") { (k, old) } else { (old, k) };
                    let better = me.order(BinOp::Lt, x, y, &st);
                    me.b.brif(better, take, &[], next, &[]);
                    me.b.switch_to(take);
                    me.store_val(key, k, &kt);
                    me.b.store(i, best, 0);
                    me.b.jump(next, &[]);
                    me.b.switch_to(next);
                });
                let has = self.b.icmp(IntCC::Sgt, len, zero);
                let r = self.map_some(ty, has, |me| {
                    let i = me.b.load(MType::I64, best, 0);
                    me.item_at(hdr, i, es)
                }, et);
                V { v: Val::M(r), place, fresh: false }
            }
            "sum" => {
                let op = add_op(&self.cx.tys.strip(et));
                let sum = self.b.slot(ei.size(), ei.align());
                let none = self.dummy(et);
                self.store_val(sum, none.v, et);
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    if let (Val::S(s), Val::S(v)) = (me.load_val(sum, et), me.load_val(a, et)) {
                        let s = me.b.bin(op, s, v);
                        me.store_val(sum, Val::S(s), et);
                    }
                });
                V::fresh(self.load_val(sum, et))
            }
            "fold" => {
                let Some(a) = args[0] else { return self.dummy(ty) };
                let i = self.cx.tys.info(ty);
                let acc = self.b.slot(i.size(), i.align());
                let v = self.expr_to(a, ty);
                let v = self.owned(v, ty);
                self.store_val(acc, v, ty);
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let so_far = me.load_val(acc, ty);
                    let r = me.apply(lam, &[(ty, V { v: so_far, place: false, fresh: false }), (et, V { v, place, fresh: false })], ty);
                    let r = me.owned(r, ty);
                    me.store_val(acc, r, ty);
                });
                V::fresh(self.load_val(acc, ty))
            }
            "flat_map" => {
                let Ty::List(ut) = self.cx.tys.strip(ty) else { return self.dummy(ty) };
                let ui = self.cx.tys.info(&ut);
                let (us, ual) = (self.b.i64(i128::from(ui.size())), self.b.i64(i128::from(ui.align())));
                let owner = self.owner();
                let out = self.b.slot(8, 8);
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let part = me.apply(lam, &[(et, V { v, place, fresh: false })], ty);
                    let Val::S(h) = part.v else { return };
                    let m = me.call_rt("x.rt.list_len", &[h], &[MType::I64])[0];
                    me.each(m, |me, j| {
                        let a = me.item_at(h, j, us);
                        let v = me.load_val(a, &ut);
                        let v = me.owned(V { v, place: part.place, fresh: part.fresh }, &ut);
                        let d = me.call_rt("x.rt.list_push", &[owner, out, us, ual], &[MType::Ptr])[0];
                        me.store_val(d, v, &ut);
                    });
                });
                V::fresh(Val::S(self.b.load(MType::Ptr, out, 0)))
            }
            "filter_map" => {
                let Ty::List(ut) = self.cx.tys.strip(ty) else { return self.dummy(ty) };
                let ot = Ty::opt((*ut).clone());
                let ui = self.cx.tys.info(&ut);
                let (us, ual) = (self.b.i64(i128::from(ui.size())), self.b.i64(i128::from(ui.align())));
                let owner = self.owner();
                let out = self.b.slot(8, 8);
                let null = self.b.null();
                self.b.store(null, out, 0);
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let r = me.apply(lam, &[(et, V { v, place, fresh: false })], &ot);
                    let (has, v, _) = me.unwrap_parts(r, &ot);
                    let (keep, next) = (me.b.blk("keep"), me.b.blk("next"));
                    me.b.brif(has, keep, &[], next, &[]);
                    me.b.switch_to(keep);
                    let v = me.owned(V { v, place: r.place, fresh: r.fresh }, &ut);
                    let d = me.call_rt("x.rt.list_push", &[owner, out, us, ual], &[MType::Ptr])[0];
                    me.store_val(d, v, &ut);
                    me.b.jump(next, &[]);
                    me.b.switch_to(next);
                });
                V::fresh(Val::S(self.b.load(MType::Ptr, out, 0)))
            }
            // 结果是 std.collections 的 `Partition`：两个列表，先是符合的。
            "partition" => {
                let info = self.cx.tys.info(ty);
                let Shape::Record(fs) = &info.shape else { return self.dummy(ty) };
                let (first, second) = (fs[0].inline() as i64, fs[1].inline() as i64);
                let out = self.b.slot(info.size(), info.align());
                let null = self.b.null();
                self.b.store(null, out, first);
                self.b.store(null, out, second);
                let owner = self.owner();
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let Val::S(c) = me.apply(lam, &[(et, V { v, place, fresh: false })], &Ty::Bool).v else { return };
                    let (yes, no) = (me.b.padd(out, first), me.b.padd(out, second));
                    let to = me.b.select(c, yes, no);
                    let d = me.call_rt("x.rt.list_push", &[owner, to, es, al], &[MType::Ptr])[0];
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let v = me.owned(V { v, place, fresh }, et);
                    me.store_val(d, v, et);
                });
                V::fresh(self.load_val(out, ty))
            }
            "sorted_with" => {
                let v = self.owned(lv, ty);
                let Val::S(h) = v else { return self.dummy(ty) };
                self.merge_sort(h, len, et, lam);
                V::fresh(Val::S(h))
            }
            "group_by" => {
                let Ty::Map(kt, _) = self.cx.tys.strip(ty) else { return self.dummy(ty) };
                let m = self.map_parts(&kt, &Ty::list(et.clone()));
                let eq = self.map_eq(&kt);
                let owner = self.owner();
                let out = self.b.slot(8, 8);
                self.each(len, |me, i| {
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let k = me.apply(lam, &[(et, V { v, place, fresh: false })], &kt);
                    let k = me.owned(k, &kt);
                    let kp = me.to_mem(k, &kt);
                    let map = me.b.load(MType::Ptr, out, 0);
                    let j = me.call_rt("x.rt.map_find", &[map, kp, m.size, eq, m.hash], &[MType::I64])[0];
                    let has = me.b.icmp(IntCC::Sge, j, zero);
                    let (old, new) = (me.b.blk("group"), me.b.blk("new_group"));
                    let (add, to) = me.b.block("add_to_group", &[MType::Ptr]);
                    me.b.brif(has, old, &[], new, &[]);
                    me.b.switch_to(old);
                    let p = me.item_at(map, j, m.size);
                    me.b.jump(add, &[p]);
                    me.b.switch_to(new);
                    let p = me.call_rt("x.rt.map_slot", &[owner, out, m.size, m.align, m.hash], &[MType::Ptr])[0];
                    me.store_val(p, k, &kt);
                    let null = me.b.null();
                    me.b.store(null, p, m.value as i64);
                    let map = me.b.load(MType::Ptr, out, 0);
                    me.call_rt("x.rt.map_added", &[map, m.size, m.hash], &[]);
                    me.b.jump(add, &[p]);
                    me.b.switch_to(add);
                    let group = me.b.padd(to[0], m.value as i64);
                    let d = me.call_rt("x.rt.list_push", &[owner, group, es, al], &[MType::Ptr])[0];
                    let a = me.item_at(hdr, i, es);
                    let v = me.load_val(a, et);
                    let v = me.owned(V { v, place, fresh }, et);
                    me.store_val(d, v, et);
                });
                V::fresh(Val::S(self.b.load(MType::Ptr, out, 0)))
            }
            _ => self.unsupported(pos, &format!("List method `{n}`"), ty),
        }
    }

    /// 就地归并排序，`before` 说第一个该不该排在第二个前面；分不出先后的保持原来的顺序。
    ///
    /// 自下而上：每一趟把相邻的两段各 `width` 项合成一段，在两块地方之间来回倒。一趟只有一个循环，
    /// 走到一段的末尾就算出下一段的范围，所以 lambda 只生成一遍。
    fn merge_sort(&mut self, hdr: Value, len: Value, et: &Ty, before: Option<(&[Ident], &Expr)>) {
        let ei = self.cx.tys.info(et);
        let size = ei.size();
        let (es, al) = (self.b.i64(i128::from(size)), self.b.i64(i128::from(ei.align())));
        let (zero, one) = (self.b.i64(0), self.b.i64(1));
        let owner = self.owner();
        let spare = self.call_rt("x.rt.list_new", &[owner, len, es, al], &[MType::Ptr])[0];
        let [src, dst, width, i, j, mid, hi] = std::array::from_fn(|_| self.b.slot(8, 8));
        self.b.store(hdr, src, 0);
        self.b.store(spare, dst, 0);
        self.b.store(one, width, 0);
        let (pass, merge, done) = (self.b.blk("sort_pass"), self.b.blk("sort_merge"), self.b.blk("sort_done"));
        self.b.jump(pass, &[]);
        self.b.switch_to(pass);
        let w = self.b.load(MType::I64, width, 0);
        let more = self.b.icmp(IntCC::Slt, w, len);
        self.b.brif(more, merge, &[], done, &[]);
        self.b.switch_to(merge);
        self.b.store(zero, hi, 0);
        let (from, to) = (self.b.load(MType::Ptr, src, 0), self.b.load(MType::Ptr, dst, 0));
        self.each(len, |me, k| {
            let (next, pick) = (me.b.blk("sort_next"), me.b.blk("sort_pick"));
            let h = me.b.load(MType::I64, hi, 0);
            let at_end = me.b.icmp(IntCC::Eq, k, h);
            me.b.brif(at_end, next, &[], pick, &[]);
            me.b.switch_to(next);
            // 剩下的不到 `width` 项时取到末尾。`width` 小于长度，加起来不会溢出。
            let upto = |me: &mut Self, x: Value| {
                let y = me.b.bin(BinaryOp::Iadd, x, w);
                let over = me.b.icmp(IntCC::Sgt, y, len);
                me.b.select(over, len, y)
            };
            let m = upto(me, k);
            let h = upto(me, m);
            me.b.store(k, i, 0);
            me.b.store(m, j, 0);
            me.b.store(m, mid, 0);
            me.b.store(h, hi, 0);
            me.b.jump(pick, &[]);
            me.b.switch_to(pick);
            let (a, b) = (me.b.load(MType::I64, i, 0), me.b.load(MType::I64, j, 0));
            let (m, h) = (me.b.load(MType::I64, mid, 0), me.b.load(MType::I64, hi, 0));
            let (left, right) = (me.item_at(from, a, es), me.item_at(from, b, es));
            let (take, tv) = me.b.block("sort_take", &[MType::I8]);
            let (has_left, both) = (me.b.blk("sort_has_left"), me.b.blk("sort_both"));
            let (yes, no) = (me.b.i8(1), me.b.i8(0));
            let c = me.b.icmp(IntCC::Slt, a, m);
            me.b.brif(c, has_left, &[], take, &[yes]);
            me.b.switch_to(has_left);
            let c = me.b.icmp(IntCC::Slt, b, h);
            me.b.brif(c, both, &[], take, &[no]);
            me.b.switch_to(both);
            // 右边的确实该在前面才取右边的，这样相同的保持原来的顺序。
            let (x, y) = (me.load_val(right, et), me.load_val(left, et));
            let r = me.apply(before, &[(et, V { v: x, place: true, fresh: false }), (et, V { v: y, place: true, fresh: false })], &Ty::Bool);
            let c = match r.v {
                Val::S(c) => c,
                _ => no,
            };
            me.b.jump(take, &[c]);
            me.b.switch_to(take);
            let item = me.b.select(tv[0], right, left);
            let d = me.item_at(to, k, es);
            me.b.memcpy(d, item, size);
            let (a1, b1) = (me.b.bin(BinaryOp::Iadd, a, one), me.b.bin(BinaryOp::Iadd, b, one));
            let (a2, b2) = (me.b.select(tv[0], a, a1), me.b.select(tv[0], b1, b));
            me.b.store(a2, i, 0);
            me.b.store(b2, j, 0);
        });
        self.b.store(to, src, 0);
        self.b.store(from, dst, 0);
        let twice = self.b.bin(BinaryOp::Iadd, w, w);
        self.b.store(twice, width, 0);
        self.b.jump(pass, &[]);
        self.b.switch_to(done);
        // 排好的在 `src`：不是 `hdr` 时搬回去。空列表的头是空的，这时两个一样，不会去读。
        let from = self.b.load(MType::Ptr, src, 0);
        let (copy, end) = (self.b.blk("sort_copy"), self.b.blk("sort_end"));
        let same = self.b.icmp(IntCC::Eq, from, hdr);
        self.b.brif(same, end, &[], copy, &[]);
        self.b.switch_to(copy);
        let (data, own) = (self.b.load(MType::Ptr, from, 0), self.b.load(MType::Ptr, hdr, 0));
        let total = self.b.bin(BinaryOp::Imul, len, es);
        self.b.memcpyv(own, data, total);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
    }

    /// 从头找，`test` 第一次为真时的位置；都不为真时是 -1。
    fn seek(&mut self, len: Value, test: impl FnOnce(&mut Self, Value) -> Value) -> Value {
        let (end, at) = self.b.block("found", &[MType::I64]);
        let (head, hv) = self.b.block("seek", &[MType::I64]);
        let z = self.b.i64(0);
        self.b.jump(head, &[z]);
        self.b.switch_to(head);
        let i = hv[0];
        let c = self.b.icmp(IntCC::Slt, i, len);
        let (body, next) = (self.b.blk("test"), self.b.blk("seek_next"));
        let none = self.b.i64(-1);
        self.b.brif(c, body, &[], end, &[none]);
        self.b.switch_to(body);
        let t = test(self, i);
        self.b.brif(t, end, &[i], next, &[]);
        self.b.switch_to(next);
        let one = self.b.i64(1);
        let i2 = self.b.bin(BinaryOp::Iadd, i, one);
        self.b.jump(head, &[i2]);
        self.b.switch_to(end);
        at[0]
    }

    /// 遍历列表，`test` 对某个元素为真时结果是 `hit`，都不为真时是 `!hit`。
    fn list_loop(&mut self, hdr: Value, len: Value, et: &Ty, mut test: impl FnMut(&mut Self, Val) -> Value, hit: bool) -> V {
        let es = self.size(et);
        let (end, vs) = self.b.block("found", &[MType::I8]);
        let (head, hv) = self.b.block("scan", &[MType::I64]);
        let z = self.b.i64(0);
        self.b.jump(head, &[z]);
        self.b.switch_to(head);
        let i = hv[0];
        let c = self.b.icmp(IntCC::Slt, i, len);
        let body = self.b.blk("test");
        let miss = self.b.i8(i128::from(!hit));
        self.b.brif(c, body, &[], end, &[miss]);
        self.b.switch_to(body);
        let data = self.b.load(MType::Ptr, hdr, 0);
        let esv = self.b.i64(i128::from(es));
        let off = self.b.bin(BinaryOp::Imul, i, esv);
        let ea = self.b.paddv(data, off);
        let ev = self.load_val(ea, et);
        let t = test(self, ev);
        let next = self.b.blk("scan_next");
        let hv2 = self.b.i8(i128::from(hit));
        self.b.brif(t, end, &[hv2], next, &[]);
        self.b.switch_to(next);
        let one = self.b.i64(1);
        let i2 = self.b.bin(BinaryOp::Iadd, i, one);
        self.b.jump(head, &[i2]);
        self.b.switch_to(end);
        V::fresh(Val::S(vs[0]))
    }

    /// 修改列表的方法，返回结果和列表的地址。先求参数，再算位置：参数里的调用可能让列表换了存放的地方。
    #[allow(clippy::too_many_arguments)]
    fn list_mutate(&mut self, base: &Expr, et: &Ty, n: &str, a0: Option<&Expr>, item: Option<&Expr>, ty: &Ty, written: Option<(&Type, &str)>) -> Option<(V, Value)> {
        let dest = self.outer_local(base).map(|b| self.level_own(b.level));
        // 放进来的一项满足列表的类型上写的限制。
        let check = |me: &mut Self, v: Val| {
            if let Some((a, what)) = written {
                me.check_written(v, et, arg_of(Some(a), "List", 0), &format!("the item put into `{what}`"));
            }
        };
        let ei = self.cx.tys.info(et);
        let sz = self.b.i64(i128::from(ei.size()));
        let al = self.b.i64(i128::from(ei.align()));
        match n {
            "push" => {
                let at = self.indexes(base);
                let v = self.towards(dest, a0?, et);
                check(self, v.v);
                self.note_part(base, a0?, v, et);
                let p = self.place_at(base, &mut at.into_iter())?;
                let o = self.own_value(p.own);
                let val = if dest.is_some() { v.v } else { self.placed(p.own, v, et) };
                let slot = self.growing(p, |me| me.call_rt("x.rt.list_push", &[o, p.addr, sz, al], &[MType::Ptr])[0]);
                self.store_val(slot, val, et);
                Some((V::z(), p.addr))
            }
            "insert" => {
                let at = self.indexes(base);
                let Val::S(i) = self.expr_to(a0?, &Ty::Int(IntK::I64)).v else { return None };
                let v = self.towards(dest, item?, et);
                check(self, v.v);
                self.note_part(base, item?, v, et);
                let p = self.place_at(base, &mut at.into_iter())?;
                let o = self.own_value(p.own);
                let val = if dest.is_some() { v.v } else { self.placed(p.own, v, et) };
                let slot = self.growing(p, |me| me.call_rt("x.rt.list_insert", &[o, p.addr, i, sz, al], &[MType::Ptr])[0]);
                self.store_val(slot, val, et);
                Some((V::z(), p.addr))
            }
            "pop" | "remove" => {
                let idx = self.indexes(base);
                let at = if n == "remove" { a0.map(|a| self.expr(a).v) } else { None };
                let p = self.place_at(base, &mut idx.into_iter())?;
                let hdr = self.b.load(MType::Ptr, p.addr, 0);
                let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let i = if n == "pop" {
                    let one = self.b.i64(1);
                    self.b.bin(BinaryOp::Isub, len, one)
                } else {
                    match at {
                        Some(Val::S(i)) => i,
                        _ => self.b.i64(0),
                    }
                };
                let oi = self.cx.tys.info(ty);
                let res = self.b.slot(oi.size(), oi.align());
                let z = self.b.i64(0);
                let ge = self.b.icmp(IntCC::Sge, i, z);
                let lt = self.b.icmp(IntCC::Slt, i, len);
                let inr = self.b.bin(BinaryOp::Band, ge, lt);
                let have = self.b.blk("take");
                let end = self.b.blk("taken");
                self.b.brif(inr, have, &[], end, &[]);
                self.b.switch_to(have);
                let data = self.b.load(MType::Ptr, hdr, 0);
                let esv = self.b.i64(i128::from(ei.size()));
                let off = self.b.bin(BinaryOp::Imul, i, esv);
                let ea = self.b.paddv(data, off);
                let one = self.b.i32(1);
                self.b.store(one, res, 0);
                let po = self.payload_off(ty);
                let pa = self.part_put(res, po, self.own, et);
                self.b.memcpy(pa, ea, ei.size());
                // 取出来的值这次调用里还能读，见 rounds.rs。
                self.drop_at(p.own, ea, et);
                self.call_rt("x.rt.list_cut", &[hdr, i, esv], &[]);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
                Some((V::fresh(Val::M(res)), p.addr))
            }
            _ => {
                // clear：长度归零（表头不在时本来就是空的）。
                let p = self.place(base)?;
                let hdr = self.b.load(MType::Ptr, p.addr, 0);
                let nul = self.b.null();
                let is_null = self.b.icmp(IntCC::Eq, hdr, nul);
                let set = self.b.blk("clear");
                let end = self.b.blk("cleared");
                self.b.brif(is_null, end, &[], set, &[]);
                self.b.switch_to(set);
                self.drop_items(p, et);
                let z = self.b.i64(0);
                self.b.store(z, hdr, 8);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
                Some((V::z(), p.addr))
            }
        }
    }
}
