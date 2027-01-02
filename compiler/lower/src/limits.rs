//! 范围和长度限制（types.md 1.3）：`U8 in 1..=128`、`String len 1..=20`。
//!
//! 类型检查以后的 `Ty` 不带限制，所以在写着类型的地方按源码里的写法检查：做记录、选择、区分类型的值时，
//! 给字段、写了类型的名字赋值时，进函数时，返回时。不满足就断线。工具和别的线调用的成员在入口另查一遍，
//! 不满足时只取消这次调用（strand.rs 的 `check_limits`）。

use x_sema::ty::Ty;
use x_syntax::ast::{Expr, ExprKind, ItemKind, MemberKind, Refine, RefineKind, Type};
use x_xir::{BinaryOp, FloatCC, FuncKind, IntCC, MType, Op, Value};

use crate::body::{Fl, Val};
use crate::layout::{up, Repr, Shape};
use crate::tools::{arg_of, int_bounds, int_range, len_bounds, range_text, refine_of};

/// 类型的写法里有没有限制，包括各层泛型参数上的。用到的记录、选择自己字段上的不算：做那些值的时候已经查过。
pub fn has_refine(t: &Type) -> bool {
    t.terms.iter().any(|tt| tt.refine.is_some() || tt.args.iter().any(has_refine))
}

/// 在诊断里怎样称呼一个位置：`order.items[…].count`。
pub fn place_text(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Name(n) => n.clone(),
        ExprKind::SelfRef => "self".into(),
        ExprKind::Field { base, name } => format!("{}.{}", place_text(base), name.name),
        ExprKind::Index { base, .. } => format!("{}[…]", place_text(base)),
        ExprKind::Paren(x) => place_text(x),
        _ => "this value".into(),
    }
}

impl Fl<'_, '_, '_, '_> {
    /// 值满足限制时是 1。限制不用查（范围和类型本身一样大）时是 `None`。
    pub fn range_ok(&mut self, v: Val, t: &Ty, r: &Refine) -> Option<Value> {
        let t = self.cx.tys.strip(t);
        match (&t, r.kind) {
            (Ty::Int(k), RefineKind::In) => {
                let (Repr::Scalar(m), Val::S(v)) = (self.repr(&t), v) else { return None };
                let (lo, hi) = int_bounds(r, *k)?;
                let (tlo, thi) = int_range(*k);
                let (ge, le) = if k.signed() { (IntCC::Sge, IntCC::Sle) } else { (IntCC::Uge, IntCC::Ule) };
                let mut ok = None;
                for (needed, cond, x) in [(lo > tlo, ge, lo), (hi < thi, le, hi)] {
                    if needed {
                        let x = self.b.iconst(m, x);
                        let c = self.b.icmp(cond, v, x);
                        ok = Some(self.both(ok, c));
                    }
                }
                ok
            }
            (Ty::Float(_), RefineKind::In) => {
                let (Repr::Scalar(m), Val::S(v)) = (self.repr(&t), v) else { return None };
                let num = |s: &str| s.replace('_', "").parse::<f64>().ok();
                let (lo, hi) = (num(&r.lo)?, num(&r.hi)?);
                let (lo, hi) = (self.b.fconst(m, lo), self.b.fconst(m, hi));
                let a = self.b.op1(Op::Fcmp { cond: FloatCC::Ge, a: v, b: lo }, MType::I8);
                let cond = if r.inclusive { FloatCC::Le } else { FloatCC::Lt };
                let b = self.b.op1(Op::Fcmp { cond, a: v, b: hi }, MType::I8);
                Some(self.both(Some(a), b))
            }
            (Ty::Str | Ty::Bytes | Ty::List(_), RefineKind::Len) => {
                let (lo, hi) = len_bounds(r)?;
                let n = match (&t, v) {
                    (Ty::Str, v) => {
                        let (p, n) = self.str_parts(v);
                        self.call_rt("x.rt.str_count", &[p, n], &[MType::I64])[0]
                    }
                    (Ty::Bytes, v) => self.str_parts(v).1,
                    (_, Val::S(h)) => self.call_rt("x.rt.list_len", &[h], &[MType::I64])[0],
                    _ => return None,
                };
                let x = self.b.i64(hi);
                let mut ok = self.b.icmp(IntCC::Sle, n, x);
                if lo > 0 {
                    let x = self.b.i64(lo);
                    let c = self.b.icmp(IntCC::Sge, n, x);
                    ok = self.both(Some(ok), c);
                }
                Some(ok)
            }
            _ => None,
        }
    }

    fn both(&mut self, a: Option<Value>, b: Value) -> Value {
        match a {
            Some(a) => self.b.bin(BinaryOp::Band, a, b),
            None => b,
        }
    }

    /// 最外面一层的限制：不满足时断线。
    fn check_top(&mut self, v: Val, t: &Ty, a: &Type, what: &str) {
        let Some(r) = refine_of(a) else { return };
        let Some(ok) = self.range_ok(v, t, r) else { return };
        let good = self.b.blk("limit_ok");
        let bad = self.b.blk("limit_bad");
        self.b.brif(ok, good, &[], bad, &[]);
        self.b.switch_to(bad);
        let what = if r.kind == RefineKind::Len { format!("the length of {what}") } else { what.to_string() };
        self.fail_text(&format!("{what} must be in {}", range_text(r)));
        self.b.switch_to(good);
    }

    /// 检查一个值满足源码里写的类型 `a` 上的限制，包括列表的每一项、`Option` 里面的值等。不满足时断线。
    /// `what` 是原因里怎样称呼它，例如 ``参数 `x` ``（不带后面的空格）。
    pub fn check_written(&mut self, v: Val, t: &Ty, a: Option<&Type>, what: &str) {
        let Some(a) = a.filter(|a| has_refine(a)) else { return };
        if !self.b.live() {
            return;
        }
        self.check_top(v, t, a, what);
        let t = self.cx.tys.strip(t);
        let part = |name: &str, i: usize| arg_of(Some(a), name, i).filter(|x| has_refine(x));
        match &t {
            Ty::List(x) => {
                if let (Some(xa), Val::S(h)) = (part("List", 0), v) {
                    let i = self.cx.tys.info(x);
                    self.check_each(h, up(i.size(), i.align()), &[(0, x, Some(xa))], what);
                }
            }
            Ty::Map(k, x) => {
                let (ka, xa) = (part("Map", 0), part("Map", 1));
                if let (true, Val::S(h)) = (ka.is_some() || xa.is_some(), v) {
                    let (ki, xi) = (self.cx.tys.info(k), self.cx.tys.info(x));
                    let (offs, all) = x_xir::xtype::record(&[ki.lay, xi.lay]);
                    self.check_each(h, up(all.size, all.align), &[(offs[0], k, ka), (offs[1], x, xa)], what);
                }
            }
            Ty::Opt(x) => self.check_case(v, &t, 1, x, part("Option", 0), what),
            Ty::Res(x, e) => {
                self.check_case(v, &t, 0, x, part("Result", 0), what);
                self.check_case(v, &t, 1, e, part("Result", 1), what);
            }
            Ty::Preview(x) => self.check_written(v, x, part("Preview", 0), what),
            _ => {}
        }
    }

    /// 标记是 `tag` 时检查里面的值。
    fn check_case(&mut self, v: Val, t: &Ty, tag: i128, x: &Ty, a: Option<&Type>, what: &str) {
        let (Some(a), Val::M(p)) = (a, v) else { return };
        let is = self.b.load(MType::I32, p, 0);
        let want = self.b.i32(tag);
        let c = self.b.icmp(IntCC::Eq, is, want);
        let inside = self.b.blk("limit_in");
        let end = self.b.blk("limit_end");
        self.b.brif(c, inside, &[], end, &[]);
        self.b.switch_to(inside);
        let off = self.payload_off(t);
        let boxed = self.cx.tys.q.boxed(x);
        let at = self.part_addr(p, off, boxed);
        let v = self.load_val(at, x);
        self.check_written(v, x, Some(a), what);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
    }

    /// 逐项检查列表（映射）。`parts` 是每一项里要查的部分：偏移、类型、写法。
    fn check_each(&mut self, header: Value, stride: u64, parts: &[(u64, &Ty, Option<&Type>)], what: &str) {
        let name = format!("x.limit.{}", self.cx.fresh_id());
        let parts: Vec<(u64, Ty, Type)> = parts.iter().filter_map(|(o, t, a)| Some((*o, (*t).clone(), (*a)?.clone()))).collect();
        let each = format!("an item in {what}");
        self.sub_fn(&name, FuncKind::Local, vec![MType::Ptr], vec![], None, move |fl, ps| {
            let n = fl.call_rt("x.rt.list_len", &[ps[0]], &[MType::I64])[0];
            let (head, i) = fl.b.block("limit_next", &[MType::I64]);
            let body = fl.b.blk("limit_item");
            let end = fl.b.blk("limit_end");
            let z = fl.b.i64(0);
            fl.b.jump(head, &[z]);
            fl.b.switch_to(head);
            let more = fl.b.icmp(IntCC::Slt, i[0], n);
            fl.b.brif(more, body, &[], end, &[]);
            fl.b.switch_to(body);
            let data = fl.b.load(MType::Ptr, ps[0], 0);
            let s = fl.b.i64(i128::from(stride));
            let off = fl.b.bin(BinaryOp::Imul, i[0], s);
            let at = fl.b.paddv(data, off);
            for (o, t, a) in &parts {
                let p = fl.b.padd(at, *o as i64);
                let v = fl.load_val(p, t);
                fl.check_written(v, t, Some(a), &each);
            }
            let one = fl.b.i64(1);
            let next = fl.b.bin(BinaryOp::Iadd, i[0], one);
            fl.b.jump(head, &[next]);
            fl.b.switch_to(end);
            fl.b.ret(&[]);
        });
        self.b.call(&name, &[header], &[]);
    }

    /// 自己定义的类型里，做值时要查的写法：记录的字段；选择的分支的字段。按声明的顺序。
    pub fn written_fields(&mut self, t: &Ty, variant: Option<&str>) -> Vec<Type> {
        let Ty::Adt(id, _) = t else { return Vec::new() };
        let Some(d) = self.cx.tys.q.def(id.m, &id.name) else { return Vec::new() };
        match (self.cx.tys.q.item(&d), variant) {
            (ItemKind::Record(r), None) => r.fields.iter().map(|f| f.ty.clone()).collect(),
            (ItemKind::Choice(c), Some(v)) => {
                c.variants.iter().find(|x| x.name.name == v).into_iter().flat_map(|x| x.fields.iter().flatten()).map(|p| p.ty.clone()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// 区分类型的底层类型的写法。
    pub fn written_base(&mut self, t: &Ty) -> Option<Type> {
        let Ty::Adt(id, _) = t else { return None };
        let d = self.cx.tys.q.def(id.m, &id.name)?;
        match self.cx.tys.q.item(&d) {
            ItemKind::Distinct(x) => Some(x.ty.clone()),
            _ => None,
        }
    }

    /// 一个位置声明时写的类型，带着限制的才返回。
    pub fn written_place(&mut self, e: &Expr) -> Option<Type> {
        let t = match &e.kind {
            ExprKind::Name(n) => match self.lookup(n) {
                Some(b) => b.limit.as_deref().cloned(),
                None => self.written_state(n),
            },
            ExprKind::Field { base, name } if matches!(base.kind, ExprKind::SelfRef) => self.written_state(&name.name),
            ExprKind::Field { base, name } => {
                let bt = self.ty_of(base);
                let i = match &self.cx.tys.info(&bt).shape {
                    Shape::Record(fs) => fs.iter().position(|f| f.name == name.name),
                    _ => None,
                };
                match i {
                    Some(i) => self.written_fields(&bt, None).into_iter().nth(i),
                    None => self.written_base(&bt),
                }
            }
            ExprKind::Index { base, .. } => {
                let a = self.written_place(base)?;
                arg_of(Some(&a), "List", 0).or_else(|| arg_of(Some(&a), "Map", 1)).cloned()
            }
            ExprKind::Paren(x) => self.written_place(x),
            _ => None,
        };
        t.filter(has_refine)
    }

    pub fn written_state(&self, n: &str) -> Option<Type> {
        self.cx.st.as_ref()?.ast.members.iter().find_map(|m| match &m.kind {
            MemberKind::Var(v) if v.name.name == n => Some(v.ty.clone()),
            MemberKind::Keep(k) if k.name.name == n => Some(k.ty.clone()),
            _ => None,
        })
    }
}
