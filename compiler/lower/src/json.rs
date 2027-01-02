//! `std.json` 的编码和解码（spec/std.md 第 9 节）：按类型生成 `x.jenc.*`（值 → 文本）和 `x.jdec.*`（文本 → 值）。
//!
//! 编码规则是 spec/agent.md 第 2 节的表。解码直接从文本写进值的内存，不经过中间的树；认字、报错都由
//! `std/x/json.x` 里的 `Cursor` 完成，这里只生成按类型分派的部分。

use x_sema::resolve::DefKind;
use x_sema::ty::{FloatK, IntK, Ty, TypeId};
use x_syntax::ast::{Arg, FnOwner, ItemKind, Refine, RefineKind, Type};
use x_xir::{BinaryOp, ConvertOp, FloatCC, FuncKind, IntCC, MType, Op, UnaryOp, Value};

use crate::body::{Fl, Own, Val, V};
use crate::build::Bid;
use crate::cx::Job;
use crate::expr::arg_for;
use crate::layout::{mangle, Field, Shape};
use crate::limits::has_refine;
use crate::tools::{arg_of, int_bounds, int_range, len_bounds, range_text, refine_of};

/// 对象里的一个字段：名字、类型、在值里的偏移、源码里写的类型（限制从它取）。
type FieldOf<'w> = (Field, Option<&'w Type>);

/// `{"名字": 内容}` 的内容。
enum Inner<'w> {
    /// 选择的分支：不带数据时是空的。
    Fields(Vec<FieldOf<'w>>),
    /// `Result`、错误的并集：直接是一个值。
    One(FieldOf<'w>),
}

impl<'x, 'a, 'c, 'w> Fl<'x, 'a, 'c, 'w> {
    /// 调用 `std.json` 的 `native fn`：都由降级生成。
    pub fn json_native(&mut self, file: usize, item: usize, targs: Vec<Ty>, args: &[Arg], ty: &Ty) -> V {
        let w = self.cx.w;
        let Some(ItemKind::Fn(fd)) = w.files[file].ast.as_ref().map(|a| &a.items[item].kind) else { return self.dummy(ty) };
        let (sig, _) = self.cx.job_sig(&Job::Item { file, item, targs: targs.clone() });
        let mut vals = Vec::new();
        for (k, (_, pt)) in sig.params.iter().enumerate() {
            let v = match arg_for(args, &sig.params, k) {
                Some(a) => self.expr_to(a, pt),
                None => self.dummy(pt),
            };
            vals.push(v);
        }
        match (fd.sig.name.name.as_str(), vals.as_slice(), targs.first()) {
            ("is_option", _, Some(t)) => V::fresh(Val::S(self.b.i8(i128::from(matches!(t, Ty::Opt(_)))))),
            ("byte_at" | "byte_of", [s, at], _) => {
                let (p, _) = self.str_parts(s.v);
                let Val::S(i) = at.v else { return self.dummy(ty) };
                let a = self.b.paddv(p, i);
                V::fresh(Val::S(self.b.load(MType::I8, a, 0)))
            }
            ("cut", [s, start, end], _) => {
                let (p, _) = self.str_parts(s.v);
                let (Val::S(i), Val::S(j)) = (start.v, end.v) else { return self.dummy(ty) };
                let a = self.b.paddv(p, i);
                let n = self.b.bin(BinaryOp::Isub, j, i);
                self.text_of(a, n)
            }
            ("as_bytes" | "as_text", [l], _) => {
                let Val::S(hdr) = l.v else { return self.dummy(ty) };
                let n = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let nul = self.b.null();
                let z = self.b.i64(0);
                let some = self.b.icmp(IntCC::Sgt, n, z);
                let have = self.b.blk("have");
                let (end, ps) = self.b.block("bytes", &[MType::Ptr]);
                self.b.brif(some, have, &[], end, &[nul]);
                self.b.switch_to(have);
                let d = self.b.load(MType::Ptr, hdr, 0);
                self.b.jump(end, &[d]);
                self.b.switch_to(end);
                self.text_of(ps[0], n)
            }
            ("encode", [v], Some(t)) => {
                let owner = self.owner();
                let sb = self.b.slot(24, 8);
                let a = self.to_mem(v.v, t);
                self.jenc_at(owner, sb, a, t);
                V::fresh(Val::M(self.sb_string(sb)))
            }
            (n @ ("decode" | "decode_strict"), [s], Some(t)) => self.json_decode(*s, n == "decode_strict", t, ty),
            _ => self.dummy(ty),
        }
    }

    /// 地址和字节数组成的字符串。
    fn text_of(&mut self, p: Value, n: Value) -> V {
        let s = self.b.slot(16, 8);
        self.b.store(p, s, 0);
        self.b.store(n, s, 8);
        V::fresh(Val::M(s))
    }

    /// `std.json` 里 X 写的函数；`owner` 是方法所属的类型。
    fn json_fn(&self, owner: Option<&str>, name: &str) -> Job {
        let w = self.cx.w;
        let file = w.std_mods.get("json").and_then(|&m| w.modules[m].files.first().copied()).expect("std.json is loaded when it is used");
        let items = &w.files[file].ast.as_ref().expect("the standard library has no syntax errors").items;
        let item = items.iter().position(|i| {
            let ItemKind::Fn(f) = &i.kind else { return false };
            let of = match &f.owner {
                Some(FnOwner::Receiver { ty, .. }) => ty.terms.first().and_then(|t| t.path.last()).map(|p| p.name.as_str()),
                Some(FnOwner::Type(id)) => Some(id.name.as_str()),
                None => None,
            };
            f.sig.name.name == name && of == owner
        });
        Job::Item { file, item: item.unwrap_or_else(|| panic!("std/x/json.x has no {name}")), targs: Vec::new() }
    }

    fn json_call(&mut self, name: &str, vals: &[V]) -> V {
        let job = self.json_fn(None, name);
        let (sig, _) = self.cx.job_sig(&job);
        let (name, step) = self.want_callee(job);
        self.call_local(&name, &sig, &[], vals, step, false)
    }

    /// 调用 `Cursor` 的方法：`c` 是它的地址。
    fn cur(&mut self, c: Value, name: &str, vals: &[V]) -> V {
        let job = self.json_fn(Some("Cursor"), name);
        let (sig, _) = self.cx.job_sig(&job);
        let (name, step) = self.want_callee(job);
        let owner = self.owner();
        self.call_local(&name, &sig, &[c, owner], vals, step, false)
    }

    fn cur_s(&mut self, c: Value, name: &str, vals: &[V]) -> Value {
        match self.cur(c, name, vals).v {
            Val::S(x) => x,
            _ => self.b.i8(0),
        }
    }

    fn const_text(&mut self, s: &str) -> V {
        V::fresh(Val::M(self.str_const(s)))
    }

    fn byte(&mut self, b: u8) -> V {
        V::fresh(Val::S(self.b.i8(i128::from(b as i8))))
    }

    // ------------------------------------------------------------ 解码

    /// `Cursor.error` 的类型 `Option[JsonErr]` 的位置：`error` 的偏移、里面 `JsonErr` 的偏移和大小。
    fn error_at(&mut self) -> (u64, u64, u64) {
        let m = *self.cx.w.std_mods.get("json").expect("std.json");
        let cur = self.cx.tys.info(&Ty::Adt(TypeId { m, name: "Cursor".into() }, Vec::new()));
        let Shape::Record(fs) = &cur.shape else { unreachable!("Cursor is a record") };
        let f = fs.iter().find(|f| f.name == "error").expect("Cursor.error").clone();
        let p = self.payload_off(&f.ty);
        let n = self.size(&Ty::Adt(TypeId { m, name: "JsonErr".into() }, Vec::new()));
        (f.inline(), f.inline() + p, n)
    }

    fn cur_failed(&mut self, c: Value) -> Value {
        let (at, ..) = self.error_at();
        let tag = self.b.load(MType::I32, c, at as i64);
        let z = self.b.i32(0);
        self.b.icmp(IntCC::Ne, tag, z)
    }

    fn json_decode(&mut self, text: V, strict: bool, t: &Ty, ty: &Ty) -> V {
        let owner = self.owner();
        let strict = V::fresh(Val::S(self.b.i8(i128::from(strict))));
        let Val::M(c) = self.json_call("cursor", &[text, strict]).v else { return self.dummy(ty) };
        let ri = self.cx.tys.info(ty);
        let res = self.b.slot(ri.size(), ri.align());
        let p = self.payload_off(ty);
        let out = self.part_put(res, p, Own::V(owner), t);
        let f = self.helper_jdec(t, None);
        self.b.call(&f, &[owner, out, c], &[MType::I8]);
        self.cur(c, "done", &[]);
        let bad = self.b.blk("json_bad");
        let end = self.b.blk("json_done");
        let failed = self.cur_failed(c);
        self.b.brif(failed, bad, &[], end, &[]);
        self.b.switch_to(bad);
        let one = self.b.i32(1);
        self.b.store(one, res, 0);
        let (_, at, n) = self.error_at();
        let e = self.b.padd(c, at as i64);
        let error = if self.cx.tys.q.boxed(t) { self.b.padd(res, p as i64) } else { out };
        self.b.memcpy(error, e, n);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
        V::fresh(Val::M(res))
    }

    /// `x.jdec.T(owner, out, cursor) -> i8`：读一个 `T` 写到 `out`。成功时是 1；失败时是 0，原因在 `cursor.error` 里。
    /// `a` 是源码里写的类型，上面的限制一起检查。
    fn helper_jdec(&mut self, t: &Ty, a: Option<&'w Type>) -> String {
        let a = a.filter(|a| !matches!(t, Ty::Adt(..)) && has_refine(a));
        let canon = self.cx.tys.canon(t);
        let mut name = format!("x.jdec.{}", mangle(&canon));
        if a.is_some() {
            name = format!("{name}.l{}", self.cx.fresh_id());
        } else if !self.cx.helpers.insert(name.clone()) {
            return name;
        }
        let t = t.clone();
        self.sub_fn(&name, FuncKind::Local, vec![MType::Ptr, MType::Ptr, MType::Ptr], vec![MType::I8], Some(0), move |fl, ps| {
            let mut d = Dec { owner: ps[0], c: ps[2], bad: fl.b.blk("bad") };
            fl.jdec(&mut d, ps[1], &t, a);
            let one = fl.b.i8(1);
            fl.b.ret(&[one]);
            fl.b.switch_to(d.bad);
            let z = fl.b.i8(0);
            fl.b.ret(&[z]);
        });
        name
    }

    /// 已经出错时返回失败。
    fn guard(&mut self, d: &Dec) {
        let failed = self.cur_failed(d.c);
        let ok = self.b.blk("ok");
        self.b.brif(failed, d.bad, &[], ok, &[]);
        self.b.switch_to(ok);
    }

    /// 读一个 `t` 写到 `out`；失败时先用 `at` 补上路径，再返回失败。
    fn jdec_in(&mut self, d: &Dec, out: Value, t: &Ty, a: Option<&'w Type>, at: impl FnOnce(&mut Self)) {
        let f = self.helper_jdec(t, a);
        let r = self.b.call(&f, &[d.owner, out, d.c], &[MType::I8])[0];
        let ok = self.b.blk("ok");
        let inside = self.b.blk("inside");
        self.b.brif(r, ok, &[], inside, &[]);
        self.b.switch_to(inside);
        at(self);
        self.b.jump(d.bad, &[]);
        self.b.switch_to(ok);
    }

    /// `ok` 不成立时报 `out_of_range`。
    fn within(&mut self, d: &Dec, ok: Value, want: &str) {
        let good = self.b.blk("in_range");
        let bad = self.b.blk("out_of_range");
        self.b.brif(ok, good, &[], bad, &[]);
        self.b.switch_to(bad);
        let w = self.const_text(want);
        self.cur(d.c, "out_of_range", &[w]);
        self.b.jump(d.bad, &[]);
        self.b.switch_to(good);
    }

    /// 长度限制。
    fn len_within(&mut self, d: &Dec, n: Value, r: Option<&Refine>) {
        let Some(r) = r.filter(|r| r.kind == RefineKind::Len) else { return };
        let Some((lo, hi)) = len_bounds(r) else { return };
        let (lo, hi) = (self.b.i64(lo), self.b.i64(hi));
        let x = self.b.icmp(IntCC::Sge, n, lo);
        let y = self.b.icmp(IntCC::Sle, n, hi);
        let ok = self.b.bin(BinaryOp::Band, x, y);
        self.within(d, ok, &format!("length {}", range_text(r)));
    }

    fn jdec(&mut self, d: &mut Dec, out: Value, t: &Ty, a: Option<&'w Type>) {
        let c = d.c;
        let r = a.and_then(refine_of);
        match t {
            Ty::Bool => {
                let v = self.cur(c, "bool", &[]);
                self.store_val(out, v.v, t);
                self.guard(d);
            }
            Ty::Int(k) => {
                let (lo, hi) = r.filter(|r| r.kind == RefineKind::In).and_then(|r| int_bounds(r, *k)).unwrap_or(int_range(*k));
                let method = if *k == IntK::U64 { "uint" } else { "int" };
                self.jdec_int(d, out, method, lo, hi, *k);
            }
            Ty::Tokens => self.jdec_int(d, out, "int", 0, i128::from(i64::MAX), IntK::I64),
            Ty::Float(k) => {
                let mut v = self.cur_s(c, "float", &[]);
                self.guard(d);
                if *k == FloatK::F32 {
                    let y = self.b.op1(Op::Unary { op: UnaryOp::Fdemote, a: v }, MType::F32);
                    // 原来是有限的，换成 F32 以后变成了无穷。
                    let (x, z) = (self.is_finite(v), self.is_finite(y));
                    let zero = self.b.i8(0);
                    let inf = self.b.icmp(IntCC::Eq, x, zero);
                    let ok = self.b.bin(BinaryOp::Bor, inf, z);
                    self.within(d, ok, "F32");
                    v = y;
                }
                self.b.store(v, out, 0);
                if let Some(r) = r.filter(|r| r.kind == RefineKind::In) {
                    let num = |s: &str| s.replace('_', "").parse::<f64>().unwrap_or(0.0);
                    let m = self.b.ty(v).unwrap_or(MType::F64);
                    let (lo, hi) = (self.b.fconst(m, num(&r.lo)), self.b.fconst(m, num(&r.hi)));
                    let x = self.b.op1(Op::Fcmp { cond: FloatCC::Ge, a: v, b: lo }, MType::I8);
                    let cond = if r.inclusive { FloatCC::Le } else { FloatCC::Lt };
                    let y = self.b.op1(Op::Fcmp { cond, a: v, b: hi }, MType::I8);
                    let ok = self.b.bin(BinaryOp::Band, x, y);
                    self.within(d, ok, &range_text(r));
                }
            }
            Ty::Char | Ty::Duration => {
                let v = self.cur(c, if *t == Ty::Char { "char" } else { "duration" }, &[]);
                self.store_val(out, v.v, t);
                self.guard(d);
            }
            Ty::Str | Ty::Bytes => {
                let v = self.cur(c, if *t == Ty::Str { "str" } else { "bytes" }, &[]);
                self.store_val(out, v.v, t);
                self.guard(d);
                if r.is_some() {
                    let (p, n) = self.str_parts(v.v);
                    let n = if *t == Ty::Str { self.call_rt("x.rt.str_count", &[p, n], &[MType::I64])[0] } else { n };
                    self.len_within(d, n, r);
                }
            }
            Ty::Unit | Ty::RangeErr | Ty::OverBudget => {
                self.cur(c, "unit", &[]);
                self.guard(d);
            }
            Ty::Preview(x) => self.jdec(d, out, x, arg_of(a, "Preview", 0)),
            Ty::Opt(x) => {
                let z = self.b.i32(0);
                self.b.store(z, out, 0);
                let none = self.cur_s(c, "null", &[]);
                self.guard(d);
                let some = self.b.blk("some");
                let end = self.b.blk("end");
                self.b.brif(none, end, &[], some, &[]);
                self.b.switch_to(some);
                let p = self.payload_off(t);
                let at = self.part_put(out, p, Own::V(d.owner), x);
                self.jdec_in(d, at, x, arg_of(a, "Option", 0), |_| {});
                let one = self.b.i32(1);
                self.b.store(one, out, 0);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
            }
            Ty::List(x) => {
                self.jdec_list(d, out, x, arg_of(a, "List", 0));
                if r.is_some() {
                    let hdr = self.b.load(MType::Ptr, out, 0);
                    let n = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                    self.len_within(d, n, r);
                }
            }
            Ty::Map(k, v) => self.jdec_map(d, out, (k, arg_of(a, "Map", 0)), (v, arg_of(a, "Map", 1))),
            Ty::Res(..) => {
                let vs = self.tagged_fields(t);
                let asts = [arg_of(a, "Result", 0), arg_of(a, "Result", 1)];
                let vs = vs.into_iter().zip(asts).map(|((n, mut fs), a)| (n, Inner::One((fs.remove(0), a)))).collect();
                self.jdec_keyed(d, out, vs, "{\"ok\": …} or {\"err\": …}");
            }
            Ty::Union(_) => {
                let vs = self.tagged_fields(t);
                let want = vs.iter().map(|(n, _)| format!("{{\"{n}\": …}}")).collect::<Vec<_>>().join(", ");
                let vs = vs.into_iter().map(|(n, mut fs)| (n, Inner::One((fs.remove(0), None)))).collect();
                self.jdec_keyed(d, out, vs, &want);
            }
            Ty::Adt(id, _) => self.jdec_adt(d, out, t, id),
            // `Json` 约束已经排除了编码不了的类型。
            _ => self.fail_text("this type cannot be decoded from JSON"),
        }
    }

    fn jdec_int(&mut self, d: &Dec, out: Value, method: &str, lo: i128, hi: i128, k: IntK) {
        // `U64` 的界限按位照放进 i64。
        let bound = |me: &mut Self, x: i128| V::fresh(Val::S(me.b.i64(i128::from(x as i64))));
        let (lo, hi) = (bound(self, lo), bound(self, hi));
        let v = self.cur_s(d.c, method, &[lo, hi]);
        self.guard(d);
        let m = match k.bits() {
            8 => MType::I8,
            16 => MType::I16,
            32 => MType::I32,
            _ => MType::I64,
        };
        let v = if m == MType::I64 { v } else { self.b.conv(ConvertOp::Itrunc, m, v) };
        self.b.store(v, out, 0);
    }

    fn is_finite(&mut self, v: Value) -> Value {
        let m = self.b.ty(v).unwrap_or(MType::F64);
        let x = self.b.bin(BinaryOp::Fsub, v, v);
        let z = self.b.fconst(m, 0.0);
        self.b.op1(Op::Fcmp { cond: FloatCC::Eq, a: x, b: z }, MType::I8)
    }

    /// 带标签的值的各个分支。
    fn tagged_fields(&mut self, t: &Ty) -> Vec<(String, Vec<Field>)> {
        match &self.cx.tys.info(t).shape {
            Shape::Tagged { variants, .. } => variants.clone(),
            _ => Vec::new(),
        }
    }

    /// 进入一层，逐项执行 `f`；`f` 之后回到开头。
    fn each_item(&mut self, d: &Dec, brace: u8, want: &str, f: impl FnOnce(&mut Self)) {
        let (b, w) = (self.byte(brace), self.const_text(want));
        self.cur(d.c, "open", &[b, w]);
        self.guard(d);
        let head = self.b.blk("next");
        let body = self.b.blk("item");
        let end = self.b.blk("closed");
        self.b.jump(head, &[]);
        self.b.switch_to(head);
        // `}` 比 `{` 大 2，`]` 比 `[` 大 2。
        let close = self.byte(brace + 2);
        let more = self.cur_s(d.c, "more", &[close]);
        self.b.brif(more, body, &[], end, &[]);
        self.b.switch_to(body);
        f(self);
        self.b.jump(head, &[]);
        self.b.switch_to(end);
        self.guard(d);
    }

    fn jdec_list(&mut self, d: &Dec, out: Value, x: &Ty, a: Option<&'w Type>) {
        let nul = self.b.null();
        self.b.store(nul, out, 0);
        let i = self.cx.tys.info(x);
        let (c, owner) = (d.c, d.owner);
        self.each_item(d, b'[', "an array", |me| {
            let hdr = me.b.load(MType::Ptr, out, 0);
            let n = me.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
            let (sz, al) = (me.b.i64(i128::from(i.size())), me.b.i64(i128::from(i.align())));
            let at = me.call_rt("x.rt.list_push", &[owner, out, sz, al], &[MType::Ptr])[0];
            me.jdec_in(d, at, x, a, |me| {
                me.cur(c, "in_index", &[V::fresh(Val::S(n))]);
            });
        });
    }

    fn jdec_map(&mut self, d: &Dec, out: Value, (k, ka): (&Ty, Option<&'w Type>), (v, va): (&Ty, Option<&'w Type>)) {
        let nul = self.b.null();
        self.b.store(nul, out, 0);
        let (c, owner) = (d.c, d.owner);
        let object = *k == Ty::Str;
        let ki = self.cx.tys.info(k);
        let count = self.b.slot(8, 8);
        let pair_want = "[key, value]";
        let (brace, want) = if object { (b'{', "an object") } else { (b'[', "an array of [key, value] items") };
        self.each_item(d, brace, want, |me| {
            let m = me.map_parts(k, v);
            let eq = me.map_eq(k);
            let kp = me.b.slot(ki.size(), ki.align());
            let n = me.b.load(MType::I64, count, 0);
            let index = V::fresh(Val::S(n));
            // 键值对的一半：没有时报类型不对。
            let half = |me: &mut Self, more: bool| {
                let close = me.byte(b']');
                let has = me.cur_s(c, "more", &[close]);
                me.guard(d);
                let good = me.b.blk("half");
                let bad = me.b.blk("not_pair");
                if more {
                    me.b.brif(has, good, &[], bad, &[]);
                } else {
                    me.b.brif(has, bad, &[], good, &[]);
                }
                me.b.switch_to(bad);
                let (w, g) = (me.const_text(pair_want), me.const_text("an array without exactly 2 items"));
                me.cur(c, "mismatch", &[w, g]);
                me.cur(c, "in_index", &[index]);
                me.b.jump(d.bad, &[]);
                me.b.switch_to(good);
            };
            if object {
                let key = me.cur(c, "key", &[]);
                me.guard(d);
                me.store_val(kp, key.v, k);
            } else {
                let (b, w) = (me.byte(b'['), me.const_text(pair_want));
                let opened = me.cur_s(c, "open", &[b, w]);
                let inside = me.b.blk("pair");
                let bad = me.b.blk("not_open");
                me.b.brif(opened, inside, &[], bad, &[]);
                me.b.switch_to(bad);
                me.cur(c, "in_index", &[index]);
                me.b.jump(d.bad, &[]);
                me.b.switch_to(inside);
                half(me, true);
                me.jdec_in(d, kp, k, ka, |me| {
                    let z = V::fresh(Val::S(me.b.i64(0)));
                    me.cur(c, "in_index", &[z]);
                    me.cur(c, "in_index", &[index]);
                });
            }
            let hdr = me.b.load(MType::Ptr, out, 0);
            let found = me.call_rt("x.rt.map_find", &[hdr, kp, m.size, eq, m.hash], &[MType::I64])[0];
            let z = me.b.i64(0);
            let has = me.b.icmp(IntCC::Sge, found, z);
            let twice = me.b.blk("same_key");
            let new = me.b.blk("new_key");
            me.b.brif(has, twice, &[], new, &[]);
            me.b.switch_to(twice);
            if object {
                me.cur(c, "same_key", &[V::tmp(Val::M(kp))]);
            } else {
                me.cur(c, "same_item", &[index]);
            }
            me.b.jump(d.bad, &[]);
            me.b.switch_to(new);
            if !object {
                half(me, true);
            }
            let at = me.call_rt("x.rt.map_slot", &[owner, out, m.size, m.align, m.hash], &[MType::Ptr])[0];
            me.b.memcpy(at, kp, ki.size());
            let value = me.b.padd(at, m.value as i64);
            me.jdec_in(d, value, v, va, |me| {
                if object {
                    me.cur(c, "in_key", &[V::tmp(Val::M(kp))]);
                } else {
                    let one = V::fresh(Val::S(me.b.i64(1)));
                    me.cur(c, "in_index", &[one]);
                    me.cur(c, "in_index", &[index]);
                }
            });
            let hdr = me.b.load(MType::Ptr, out, 0);
            me.call_rt("x.rt.map_added", &[hdr, m.size, m.hash], &[]);
            if !object {
                half(me, false);
            }
            let one = me.b.i64(1);
            let n = me.b.bin(BinaryOp::Iadd, n, one);
            me.b.store(n, count, 0);
        });
    }

    /// 依次比较 `s` 和各个名字，相同时跳到对应的块；都不同时落在后面。
    fn by_name(&mut self, s: Value, names: &[(String, Bid)]) {
        let (p, n) = self.str_parts(Val::M(s));
        for (name, to) in names {
            let (q, m) = self.text(name);
            let e = self.call_rt("x.rt.str_eq", &[p, n, q, m], &[MType::I8])[0];
            let next = self.b.blk("other");
            self.b.brif(e, *to, &[], next, &[]);
            self.b.switch_to(next);
        }
    }

    /// 一个对象，字段写进以 `base` 开头的值。
    fn jdec_fields(&mut self, d: &Dec, base: Value, fs: &[FieldOf<'w>], record: Option<&Ty>) {
        let c = d.c;
        let seen = self.b.slot(fs.len() as u64, 1);
        self.each_item(d, b'{', "an object", |me| {
            let key = me.cur(c, "key", &[]);
            me.guard(d);
            let kp = me.to_mem(key.v, &Ty::Str);
            let next = me.b.blk("field_done");
            let names: Vec<(String, Bid)> = fs.iter().map(|(f, _)| (f.name.clone(), me.b.blk("field"))).collect();
            me.by_name(kp, &names);
            me.cur(c, "extra", &[V::tmp(Val::M(kp))]);
            let failed = me.cur_failed(c);
            let inside = me.b.blk("inside");
            me.b.brif(failed, inside, &[], next, &[]);
            // `extra` 严格时自己写了路径；跳过的值里只会有写法错误，不带路径。
            me.b.switch_to(inside);
            me.b.jump(d.bad, &[]);
            for (i, ((f, a), (_, b))) in fs.iter().zip(&names).enumerate() {
                me.b.switch_to(*b);
                let old = me.b.load(MType::I8, seen, i as i64);
                let twice = me.b.blk("same_key");
                let new = me.b.blk("new_key");
                me.b.brif(old, twice, &[], new, &[]);
                me.b.switch_to(twice);
                me.cur(c, "same_key", &[V::tmp(Val::M(kp))]);
                me.b.jump(d.bad, &[]);
                me.b.switch_to(new);
                let one = me.b.i8(1);
                me.b.store(one, seen, i as i64);
                let at = me.part_put(base, f.offset(), Own::V(d.owner), &f.ty);
                me.jdec_in(d, at, &f.ty, *a, |me| {
                    me.cur(c, "in_key", &[V::tmp(Val::M(kp))]);
                });
                me.b.jump(next, &[]);
            }
            me.b.switch_to(next);
        });
        // 缺字段先补默认值，显式的 null 已在读键时处理。
        for (i, (f, _)) in fs.iter().enumerate() {
            let has = self.b.load(MType::I8, seen, i as i64);
            let absent = self.b.blk("absent");
            let next = self.b.blk("present");
            self.b.brif(has, next, &[], absent, &[]);
            self.b.switch_to(absent);
            if let Some(v) = record.and_then(|t| self.field_default(t, i, &f.ty)) {
                self.check_written(v.v, &f.ty, fs[i].1, &format!("field `{}`", f.name));
                let val = self.owned(v, &f.ty);
                let a = self.part_put(base, f.offset(), Own::V(d.owner), &f.ty);
                self.store_val(a, val, &f.ty);
                self.b.jump(next, &[]);
            } else if matches!(f.ty, Ty::Opt(_)) {
                let z = self.b.i32(0);
                self.b.store(z, base, f.inline() as i64);
                self.b.jump(next, &[]);
            } else {
                let k = self.const_text(&f.name);
                self.cur(c, "missing", &[k]);
                self.b.jump(d.bad, &[]);
            }
            self.b.switch_to(next);
        }
    }

    /// `{"名字": 内容}`，或者不带数据的分支的名字；标签写在 `out` 开头。
    fn jdec_keyed(&mut self, d: &Dec, out: Value, vs: Vec<(String, Inner<'w>)>, want: &str) {
        let c = d.c;
        let done = self.b.blk("chosen");
        let plain: Vec<bool> = vs.iter().map(|(_, i)| matches!(i, Inner::Fields(fs) if fs.is_empty())).collect();
        let wrong = |me: &mut Self, want: &str, got: V| {
            let w = me.const_text(want);
            me.cur(c, "mismatch", &[w, got]);
            me.b.jump(d.bad, &[]);
        };
        let tag = |me: &mut Self, i: usize| {
            let t = me.b.i32(i as i128);
            me.b.store(t, out, 0);
        };
        if plain.iter().any(|p| *p) {
            let b = self.cur_s(c, "peek", &[]);
            let q = self.b.i64(34);
            let is = self.b.icmp(IntCC::Eq, b, q);
            let name = self.b.blk("name");
            let object = self.b.blk("object");
            self.b.brif(is, name, &[], object, &[]);
            self.b.switch_to(name);
            let s = self.cur(c, "str", &[]);
            self.guard(d);
            let sp = self.to_mem(s.v, &Ty::Str);
            let names: Vec<(String, Bid)> = vs.iter().map(|(n, _)| (n.clone(), self.b.blk("variant"))).collect();
            self.by_name(sp, &names);
            wrong(self, want, V::tmp(Val::M(sp)));
            for (i, (n, b)) in names.iter().enumerate() {
                self.b.switch_to(*b);
                if plain[i] {
                    tag(self, i);
                    self.b.jump(done, &[]);
                } else {
                    wrong(self, &format!("{{\"{n}\": {{…}}}} (this case carries data)"), V::tmp(Val::M(sp)));
                }
            }
            self.b.switch_to(object);
        }
        if plain.iter().all(|p| *p) {
            let w = self.const_text(want);
            self.cur(c, "wrong", &[w]);
            self.b.jump(d.bad, &[]);
            self.b.switch_to(done);
            return;
        }
        let (b, w) = (self.byte(b'{'), self.const_text(want));
        self.cur(c, "open", &[b, w]);
        self.guard(d);
        let close = self.byte(b'}');
        let more = self.cur_s(c, "more", &[close]);
        self.guard(d);
        let one = self.b.blk("one_key");
        let empty = self.b.blk("no_key");
        self.b.brif(more, one, &[], empty, &[]);
        self.b.switch_to(empty);
        let g = self.const_text("an empty object");
        wrong(self, want, g);
        self.b.switch_to(one);
        let key = self.cur(c, "key", &[]);
        self.guard(d);
        let kp = self.to_mem(key.v, &Ty::Str);
        let names: Vec<(String, Bid)> = vs.iter().map(|(n, _)| (n.clone(), self.b.blk("variant"))).collect();
        self.by_name(kp, &names);
        wrong(self, want, V::tmp(Val::M(kp)));
        let last = self.b.blk("last_key");
        for (i, ((n, inner), (_, b))) in vs.iter().zip(&names).enumerate() {
            self.b.switch_to(*b);
            tag(self, i);
            match inner {
                Inner::Fields(fs) if fs.is_empty() => {
                    let g = self.const_text("an object");
                    wrong(self, &format!("\"{n}\" (this case carries no data)"), g);
                    continue;
                }
                Inner::Fields(fs) => {
                    // 单独一个函数：出错时要在路径里补上分支名。
                    let f = self.fields_fn(out, d, fs);
                    self.b.switch_to(f.0);
                    self.cur(c, "in_key", &[V::tmp(Val::M(kp))]);
                    self.b.jump(d.bad, &[]);
                    self.b.switch_to(f.1);
                }
                Inner::One((f, a)) => {
                    let at = self.part_put(out, f.offset(), Own::V(d.owner), &f.ty);
                    self.jdec_in(d, at, &f.ty, *a, |me| {
                        me.cur(c, "in_key", &[V::tmp(Val::M(kp))]);
                    });
                }
            }
            self.b.jump(last, &[]);
        }
        self.b.switch_to(last);
        let close = self.byte(b'}');
        let more = self.cur_s(c, "more", &[close]);
        self.guard(d);
        let many = self.b.blk("many_keys");
        self.b.brif(more, many, &[], done, &[]);
        self.b.switch_to(many);
        let g = self.const_text("an object with more than one key");
        wrong(self, want, g);
        self.b.switch_to(done);
    }

    /// 在当前函数里读一个对象的字段，失败时跳到单独的块。返回（失败的块，成功的块）。
    fn fields_fn(&mut self, base: Value, d: &Dec, fs: &[FieldOf<'w>]) -> (Bid, Bid) {
        let inner = Dec { owner: d.owner, c: d.c, bad: self.b.blk("branch_bad") };
        self.jdec_fields(&inner, base, fs, None);
        let ok = self.b.blk("branch_ok");
        self.b.jump(ok, &[]);
        (inner.bad, ok)
    }

    /// 自己定义的类型。
    fn jdec_adt(&mut self, d: &mut Dec, out: Value, t: &Ty, id: &TypeId) {
        let item = self.cx.tys.q.def(id.m, &id.name).map(|x| self.cx.tys.q.item(&x));
        let info = self.cx.tys.info(t);
        match (self.cx.tys.q.kind(id), &info.shape, item) {
            (Some(DefKind::Distinct), _, Some(ItemKind::Distinct(x))) => {
                let base = self.cx.tys.q.distinct_base(id);
                self.jdec_in(d, out, &base, Some(&x.ty), |_| {});
            }
            (Some(DefKind::Record), Shape::Record(fs), Some(ItemKind::Record(r))) => {
                let fs: Vec<FieldOf<'w>> = fs.iter().cloned().zip(r.fields.iter().map(|f| Some(&f.ty))).collect();
                self.jdec_fields(d, out, &fs, Some(t));
            }
            _ if self.is_json_value(id) => self.jdec_value(d, out, t),
            (Some(DefKind::Choice), Shape::Tagged { variants, .. }, Some(ItemKind::Choice(c))) => {
                let mut vs = Vec::new();
                for ((n, fs), v) in variants.iter().zip(&c.variants) {
                    let asts = v.fields.iter().flatten().map(|p| Some(&p.ty));
                    vs.push((n.clone(), Inner::Fields(fs.iter().cloned().zip(asts).collect())));
                }
                let names: Vec<String> =
                    variants.iter().map(|(n, fs)| if fs.is_empty() { format!("\"{n}\"") } else { format!("{{\"{n}\": {{…}}}}") }).collect();
                self.jdec_keyed(d, out, vs, &names.join(", "));
            }
            _ => self.fail_text("this type cannot be decoded from JSON"),
        }
    }

    pub fn is_json_value(&self, id: &TypeId) -> bool {
        id.name == "Value" && self.cx.w.std_mods.get("json") == Some(&id.m)
    }

    /// 任意的 JSON（`json.Value`）。
    fn jdec_value(&mut self, d: &Dec, out: Value, t: &Ty) {
        let vs = self.tagged_fields(t);
        let b = self.cur_s(d.c, "peek", &[]);
        let end = self.b.blk("value_done");
        for (brace, name) in [(b'{', "object"), (b'[', "list")] {
            let i = vs.iter().position(|(n, _)| n == name).expect("a case of json.Value");
            let q = self.b.i64(i128::from(brace));
            let is = self.b.icmp(IntCC::Eq, b, q);
            let yes = self.b.blk(name);
            let no = self.b.blk("other");
            self.b.brif(is, yes, &[], no, &[]);
            self.b.switch_to(yes);
            let tag = self.b.i32(i as i128);
            self.b.store(tag, out, 0);
            let f = &vs[i].1[0];
            let at = self.part_put(out, f.offset(), Own::V(d.owner), &f.ty);
            self.jdec_in(d, at, &f.ty, None, |_| {});
            self.b.jump(end, &[]);
            self.b.switch_to(no);
        }
        let v = self.cur(d.c, "scalar", &[]);
        self.guard(d);
        self.store_val(out, v.v, t);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
    }

    // ------------------------------------------------------------ 编码

    /// `x.jenc.T(owner, sb, a)`：把 `a` 处的值的 JSON 追加到构造器 `sb`。
    fn helper_jenc(&mut self, t: &Ty) -> String {
        let canon = self.cx.tys.canon(t);
        let name = format!("x.jenc.{}", mangle(&canon));
        if !self.cx.helpers.insert(name.clone()) {
            return name;
        }
        let t = t.clone();
        self.sub_fn(&name, FuncKind::Local, vec![MType::Ptr, MType::Ptr, MType::Ptr], vec![], Some(0), move |fl, ps| {
            fl.jenc(ps[0], ps[1], ps[2], &t);
            fl.b.ret(&[]);
        });
        name
    }

    /// 简单的值就地写，别的调用它的编码函数。
    fn jenc_at(&mut self, owner: Value, sb: Value, a: Value, t: &Ty) {
        match t {
            Ty::Bool | Ty::Int(_) | Ty::Str | Ty::Tokens | Ty::Unit | Ty::RangeErr | Ty::OverBudget => self.jenc(owner, sb, a, t),
            _ => {
                let f = self.helper_jenc(t);
                self.b.call(&f, &[owner, sb, a], &[]);
            }
        }
    }

    /// 字符串，带引号和转义。
    fn jenc_str(&mut self, owner: Value, sb: Value, s: Val) {
        let (p, n) = self.str_parts(s);
        self.call_rt("x.rt.json_str", &[owner, sb, p, n], &[]);
    }

    /// 一列项：`[`、`]` 之间，用逗号隔开。
    fn jenc_items(&mut self, owner: Value, sb: Value, n: Value, (open, close): (&str, &str), f: impl FnOnce(&mut Self, Value)) {
        self.push_text(owner, sb, open);
        self.each(n, |me, i| {
            let z = me.b.i64(0);
            let first = me.b.icmp(IntCC::Eq, i, z);
            let sep = me.b.blk("sep");
            let elem = me.b.blk("elem");
            me.b.brif(first, elem, &[], sep, &[]);
            me.b.switch_to(sep);
            me.push_text(owner, sb, ",");
            me.b.jump(elem, &[]);
            me.b.switch_to(elem);
            f(me, i);
        });
        self.push_text(owner, sb, close);
    }

    fn jenc_fields(&mut self, owner: Value, sb: Value, a: Value, fs: &[Field]) {
        for (k, f) in fs.iter().enumerate() {
            self.push_text(owner, sb, &format!("{}\"{}\":", if k == 0 { "{" } else { "," }, f.name));
            let at = self.part_addr(a, f.offset(), f.boxed);
            self.jenc_at(owner, sb, at, &f.ty);
        }
        self.push_text(owner, sb, if fs.is_empty() { "{}" } else { "}" });
    }

    fn jenc(&mut self, owner: Value, sb: Value, a: Value, t: &Ty) {
        match t {
            Ty::Bool | Ty::Int(_) => {
                let v = self.load_val(a, t);
                self.fmt_append(owner, sb, v, t);
            }
            Ty::Tokens => {
                let v = self.load_val(a, t);
                self.fmt_append(owner, sb, v, &Ty::Int(IntK::I64));
            }
            Ty::Str => self.jenc_str(owner, sb, Val::M(a)),
            Ty::Bytes => {
                let s = self.json_call("base64", &[V::tmp(Val::M(a))]);
                self.jenc_str(owner, sb, s.v);
            }
            Ty::Char | Ty::Duration => {
                let v = self.load_val(a, t);
                let (p, n) = self.format_one(v, t);
                let s = self.text_of(p, n);
                self.jenc_str(owner, sb, s.v);
            }
            Ty::Unit | Ty::RangeErr | Ty::OverBudget => self.push_text(owner, sb, "null"),
            Ty::Float(_) => {
                let v = self.load_val(a, t);
                let Val::S(x) = v else { return };
                let fin = self.is_finite(x);
                let yes = self.b.blk("finite");
                let no = self.b.blk("special");
                let end = self.b.blk("done");
                self.b.brif(fin, yes, &[], no, &[]);
                self.b.switch_to(yes);
                self.fmt_append(owner, sb, v, t);
                self.b.jump(end, &[]);
                self.b.switch_to(no);
                let m = self.b.ty(x).unwrap_or(MType::F64);
                let z = self.b.fconst(m, 0.0);
                for (cond, text) in [(FloatCC::Gt, "\"Infinity\""), (FloatCC::Lt, "\"-Infinity\"")] {
                    let is = self.b.op1(Op::Fcmp { cond, a: x, b: z }, MType::I8);
                    let (y, n) = (self.b.blk("inf"), self.b.blk("other"));
                    self.b.brif(is, y, &[], n, &[]);
                    self.b.switch_to(y);
                    self.push_text(owner, sb, text);
                    self.b.jump(end, &[]);
                    self.b.switch_to(n);
                }
                self.push_text(owner, sb, "\"NaN\"");
                self.b.jump(end, &[]);
                self.b.switch_to(end);
            }
            Ty::Preview(x) => self.jenc(owner, sb, a, x),
            Ty::List(x) => {
                let hdr = self.b.load(MType::Ptr, a, 0);
                let n = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let size = self.size(x);
                self.jenc_items(owner, sb, n, ("[", "]"), |me, i| {
                    let d = me.b.load(MType::Ptr, hdr, 0);
                    let sz = me.b.i64(i128::from(size));
                    let off = me.b.bin(BinaryOp::Imul, i, sz);
                    let at = me.b.paddv(d, off);
                    me.jenc_at(owner, sb, at, x);
                });
            }
            Ty::Map(k, v) => {
                let hdr = self.b.load(MType::Ptr, a, 0);
                let n = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let m = self.map_parts(k, v);
                let object = **k == Ty::Str;
                self.jenc_items(owner, sb, n, if object { ("{", "}") } else { ("[", "]") }, |me, i| {
                    let d = me.b.load(MType::Ptr, hdr, 0);
                    let off = me.b.bin(BinaryOp::Imul, i, m.size);
                    let at = me.b.paddv(d, off);
                    if !object {
                        me.push_text(owner, sb, "[");
                    }
                    me.jenc_at(owner, sb, at, k);
                    me.push_text(owner, sb, if object { ":" } else { "," });
                    let at = me.b.padd(at, m.value as i64);
                    me.jenc_at(owner, sb, at, v);
                    if !object {
                        me.push_text(owner, sb, "]");
                    }
                });
            }
            Ty::Opt(_) => {
                let vs = self.tagged_fields(t);
                self.jenc_tagged(owner, sb, a, &vs, |_, fs| if fs.is_empty() { Wrap::Text("null".into()) } else { Wrap::Bare });
            }
            Ty::Res(..) | Ty::Union(_) => {
                let vs = self.tagged_fields(t);
                self.jenc_tagged(owner, sb, a, &vs, |_, _| Wrap::Key);
            }
            Ty::Adt(id, _) => {
                let info = self.cx.tys.info(t);
                match (self.cx.tys.q.kind(id), &info.shape) {
                    (Some(DefKind::Distinct), _) => {
                        let base = self.cx.tys.q.distinct_base(id);
                        self.jenc_at(owner, sb, a, &base);
                    }
                    (Some(DefKind::Record), Shape::Record(fs)) => self.jenc_fields(owner, sb, a, fs),
                    (_, Shape::Tagged { variants, .. }) if self.is_json_value(id) => {
                        self.jenc_tagged(owner, sb, a, variants, |n, _| match n {
                            "null" => Wrap::Text("null".into()),
                            "big" => Wrap::Raw,
                            _ => Wrap::Bare,
                        });
                    }
                    (_, Shape::Tagged { variants, .. }) => {
                        self.jenc_tagged(owner, sb, a, variants, |n, fs| if fs.is_empty() { Wrap::Text(format!("\"{n}\"")) } else { Wrap::Fields });
                    }
                    _ => {}
                }
            }
            // `Json` 约束已经排除了编码不了的类型。
            _ => self.fail_text("this type cannot be encoded as JSON"),
        }
    }

    /// 带标签的值：每个分支按 `how` 写。
    fn jenc_tagged(&mut self, owner: Value, sb: Value, a: Value, vs: &[(String, Vec<Field>)], how: impl Fn(&str, &[Field]) -> Wrap) {
        let tag = self.b.load(MType::I32, a, 0);
        let end = self.b.blk("done");
        let blocks: Vec<Bid> = vs.iter().map(|_| self.b.blk("variant")).collect();
        let Some((&dflt, rest)) = blocks.split_last() else { return };
        let cases: Vec<(i128, Bid)> = rest.iter().enumerate().map(|(i, b)| (i as i128, *b)).collect();
        self.b.switch(tag, dflt, &cases);
        for ((n, fs), b) in vs.iter().zip(blocks) {
            self.b.switch_to(b);
            let first = fs.first().map(|f| (self.part_addr(a, f.offset(), f.boxed), f.ty.clone()));
            match (how(n, fs), first) {
                (Wrap::Text(s), _) => self.push_text(owner, sb, &s),
                (Wrap::Fields, _) => {
                    self.push_text(owner, sb, &format!("{{\"{n}\":"));
                    self.jenc_fields(owner, sb, a, fs);
                    self.push_text(owner, sb, "}");
                }
                (Wrap::Bare, Some((at, t))) => self.jenc_at(owner, sb, at, &t),
                (Wrap::Raw, Some((at, _))) => {
                    let s = self.json_call("raw", &[V::tmp(Val::M(at))]);
                    let (p, k) = self.str_parts(s.v);
                    self.call_rt("x.rt.sb_push", &[owner, sb, p, k], &[]);
                }
                (Wrap::Key, Some((at, t))) => {
                    self.push_text(owner, sb, &format!("{{\"{n}\":"));
                    self.jenc_at(owner, sb, at, &t);
                    self.push_text(owner, sb, "}");
                }
                _ => {}
            }
            self.b.jump(end, &[]);
        }
        self.b.switch_to(end);
    }
}

/// 解码函数里到处要用的：主人、`Cursor` 的地址、返回失败的块。
struct Dec {
    owner: Value,
    c: Value,
    bad: Bid,
}

/// 带标签的值的一个分支怎么写。
enum Wrap {
    /// 固定的文字。
    Text(String),
    /// 数据本身，没有分支名。
    Bare,
    /// 数据是一个数的写法，照抄。
    Raw,
    /// `{"分支名": 数据}`。
    Key,
    /// `{"分支名": {字段...}}`。
    Fields,
}
