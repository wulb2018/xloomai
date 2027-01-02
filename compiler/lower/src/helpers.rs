//! 辅助函数：按类型生成的深复制（`x.clone.*`）、相等比较（`x.eq.*`）、格式化（`x.fmt.*`），
//! 以及从 rt.xir 按需复制进单元的固定辅助函数（`x.rt.*`）。

use std::sync::OnceLock;

use x_sema::ty::Ty;
use x_xir::{BinaryOp, ConvertOp, FloatCC, FuncKind, Host, IntCC, MType, Op, StepSpec, StepUse, Unit, Value};

use crate::body::{Fl, Own, Val};
use crate::layout::{mangle, Repr, Shape};

/// 见 [`Fl::map_parts`]。
pub struct MapParts {
    /// 一项的类型：`{ key: K, value: V }`。
    pub pair: Ty,
    pub size: Value,
    pub align: Value,
    /// 值在一项里的偏移（键在 0 处）。
    pub value: u64,
    pub hash: Value,
}

fn rt_unit() -> &'static Unit {
    static RT: OnceLock<Unit> = OnceLock::new();
    RT.get_or_init(|| {
        let (u, d) = x_xir::parse(crate::RT);
        assert!(d.is_empty(), "rt.xir has an error: {d:?}");
        u
    })
}

impl<'x, 'a, 'c, 'w> Fl<'x, 'a, 'c, 'w> {
    /// 调用 rt.xir 里的固定辅助函数：第一次用到时把它（和它用到的函数、数据）复制进单元。
    pub fn call_rt(&mut self, name: &str, args: &[Value], rets: &[MType]) -> Vec<Value> {
        self.ensure_rt(name);
        self.b.call(name, args, rets)
    }

    fn ensure_rt(&mut self, name: &str) {
        if !self.cx.helpers.insert(name.to_string()) {
            return;
        }
        let rt = rt_unit();
        let Some(f) = rt.func(name) else { return };
        let mut deps = Vec::new();
        for b in &f.blocks {
            for i in &b.insts {
                match &i.op {
                    Op::Call { func, .. } => deps.push(func.clone()),
                    Op::Data(d) if self.cx.helpers.insert(format!("data {d}")) => {
                        if let Some(x) = rt.data.iter().find(|x| x.name == *d) {
                            self.cx.unit.data.push(x.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
        self.cx.add_func(f.clone());
        for d in deps {
            self.ensure_rt(&d);
        }
    }

    /// 生成一个辅助函数：`f` 往函数体里写代码。主人是第 `owner` 个参数（没有时用这次调用的主人）。
    pub fn sub_fn<F>(&mut self, name: &str, kind: FuncKind, params: Vec<MType>, rets: Vec<MType>, owner: Option<usize>, f: F)
    where
        F: for<'y> FnOnce(&mut Fl<'y, 'a, 'c, 'w>, &[Value]),
    {
        let (mut b, ps) = crate::build::FB::new(name, kind, params, rets);
        // v0.2 的状态机（`pay` 的体、`together` 的分支，xir.md 13.1）：入口块读出恢复点和帧开头的 env（分支还有序号），
        // 交给 `f` 的参数换成它们。
        let step = match &kind {
            FuncKind::StepWith(s) => Some(s.purpose),
            _ => None,
        };
        let (ps, head) = match step {
            Some(purpose) => {
                let fp = ps[0];
                let k = b.load(MType::I32, fp, 0);
                let mut vs = vec![b.load(MType::Ptr, fp, 8)];
                if purpose == StepUse::Branch {
                    vs.push(b.load(MType::I64, fp, 16));
                }
                let entry = b.entry();
                let start = b.blk("start");
                b.pin(start);
                b.switch_to(start);
                (vs, Some((fp, k, entry, start, purpose)))
            }
            None => (ps, None),
        };
        let own = match owner {
            Some(i) => Own::V(ps[i]),
            None => Own::Call,
        };
        let ret_ty = self.ret_ty.clone();
        let subst = self.subst.clone();
        let file = self.cx.file;
        let mut fl = Fl::new(&mut *self.cx, b, ret_ty, crate::body::RetMode::Forbidden, own);
        fl.subst = subst;
        fl.try_ = crate::body::TryMode::Forbidden;
        if let Some((fp, ..)) = head {
            fl.stepping = Some(crate::step::Stepping { frame: fp, resumes: Vec::new() });
        }
        f(&mut fl, &ps);
        if let Some((fp, k, entry, start, purpose)) = head {
            let st = fl.stepping.take().expect("a state machine");
            let cases: Vec<(i128, crate::build::Bid)> = st.resumes.iter().enumerate().map(|(i, b)| (i as i128 + 1, *b)).collect();
            fl.b.set_entry_switch(entry, k, start, &cases);
            let header = if purpose == StepUse::Branch { 24 } else { 16 };
            let frame = fl.b.stepify(fp, header, 8, &st.resumes);
            fl.b.kind = FuncKind::StepWith(StepSpec { purpose, frame: Some(frame) });
        }
        let Fl { b, .. } = fl;
        let func = b.finish();
        self.cx.file = file;
        self.cx.add_func(func);
    }

    // ------------------------------------------------------------ 深复制

    /// 一个类型用一个的辅助函数 `<名字>.T(owner, …)`，没有结果。第一次用到时生成。
    pub fn helper<F>(&mut self, name: &str, ty: &Ty, params: Vec<MType>, f: F) -> String
    where
        F: for<'y> FnOnce(&mut Fl<'y, 'a, 'c, 'w>, &[Value], &Ty),
    {
        let canon = self.cx.tys.canon(ty);
        let name = format!("{name}.{}", mangle(&canon));
        if self.cx.helpers.insert(name.clone()) {
            let ty = ty.clone();
            self.sub_fn(&name, FuncKind::Local, params, vec![], Some(0), move |fl, ps| f(fl, ps, &ty));
        }
        name
    }

    /// `x.clone.T(owner, dst, src)`：把 `src` 处的值复制到 `dst`，堆上的部分在 `owner` 名下另做一份。
    pub fn helper_clone(&mut self, ty: &Ty) -> String {
        self.helper_copy(ty, false)
    }

    /// `keep`：`x.keep.T(owner, dst, src)`，同样复制，但已经活得和 `owner` 一样久的文字不另做一份（xir.md 7.1）。
    pub fn helper_copy(&mut self, ty: &Ty, keep: bool) -> String {
        let name = if keep { "x.keep" } else { "x.clone" };
        self.helper(name, ty, vec![MType::Ptr, MType::Ptr, MType::Ptr], move |fl, ps, ty| {
            fl.clone_body(ps[0], ps[1], ps[2], ty, keep);
            fl.b.ret(&[]);
        })
    }

    fn clone_body(&mut self, owner: Value, dst: Value, src: Value, ty: &Ty, shared: bool) {
        if self.walk(ty, crate::tree::Walk::Copy(shared), owner, src, dst) { return }
        let st = self.cx.tys.strip(ty);
        let info = self.cx.tys.info(&st);
        match info.shape.clone() {
            Shape::Str => {
                let p = self.b.load(MType::Ptr, src, 0);
                let n = self.b.load(MType::I64, src, 8);
                self.b.store(n, dst, 8);
                let z = self.b.i64(0);
                let empty = self.b.icmp(IntCC::Eq, n, z);
                let copy = self.b.blk("copy");
                let keep = self.b.blk("empty");
                let end = self.b.blk("done");
                self.b.brif(empty, keep, &[], copy, &[]);
                self.b.switch_to(keep);
                self.b.store(p, dst, 0);
                self.b.jump(end, &[]);
                self.b.switch_to(copy);
                let q = if shared {
                    self.b.host1(Host::OwnerKeep { owner, ptr: p, len: n })
                } else {
                    let q = self.b.allocv(owner, n, 1);
                    self.b.memcpyv(q, p, n);
                    q
                };
                self.b.store(q, dst, 0);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
            }
            Shape::List(et) => {
                let hdr = self.b.load(MType::Ptr, src, 0);
                let nul = self.b.null();
                let is_null = self.b.icmp(IntCC::Eq, hdr, nul);
                let empty = self.b.blk("empty");
                let have = self.b.blk("have");
                let end = self.b.blk("done");
                self.b.brif(is_null, empty, &[], have, &[]);
                self.b.switch_to(empty);
                self.b.store(nul, dst, 0);
                self.b.jump(end, &[]);
                self.b.switch_to(have);
                let ei = self.cx.tys.info(&et);
                let len = self.b.load(MType::I64, hdr, 8);
                let sz = self.b.i64(i128::from(ei.size()));
                let al = self.b.i64(i128::from(ei.align()));
                let new = self.call_rt("x.rt.list_new", &[owner, len, sz, al], &[MType::Ptr])[0];
                self.b.store(new, dst, 0);
                let nd = self.b.load(MType::Ptr, new, 0);
                let od = self.b.load(MType::Ptr, hdr, 0);
                if self.cx.tys.has_heap(&et) {
                    let f = self.helper_copy(&et, shared);
                    let (head, hv) = self.b.block("each", &[MType::I64]);
                    let body = self.b.blk("item");
                    let z = self.b.i64(0);
                    self.b.jump(head, &[z]);
                    self.b.switch_to(head);
                    let i = hv[0];
                    let c = self.b.icmp(IntCC::Slt, i, len);
                    self.b.brif(c, body, &[], end, &[]);
                    self.b.switch_to(body);
                    let off = self.b.bin(BinaryOp::Imul, i, sz);
                    let d = self.b.paddv(nd, off);
                    let s = self.b.paddv(od, off);
                    self.b.call(&f, &[owner, d, s], &[]);
                    let one = self.b.i64(1);
                    let i2 = self.b.bin(BinaryOp::Iadd, i, one);
                    self.b.jump(head, &[i2]);
                } else {
                    let n = self.b.bin(BinaryOp::Imul, len, sz);
                    self.b.memcpyv(nd, od, n);
                    self.b.jump(end, &[]);
                }
                self.b.switch_to(end);
            }
            Shape::Record(fs) => {
                self.b.memcpy(dst, src, info.size());
                for f in fs {
                    if self.cx.tys.has_heap(&f.ty) {
                        let h = self.helper_copy(&f.ty, shared);
                        let d = if f.boxed { self.part_put(dst, f.offset(), Own::V(owner), &f.ty) } else { self.part_addr(dst, f.inline(), false) };
                        let s = self.part_addr(src, f.offset(), f.boxed);
                        self.b.call(&h, &[owner, d, s], &[]);
                    }
                }
            }
            Shape::Tagged { variants, .. } => {
                self.b.memcpy(dst, src, info.size());
                let heapy: Vec<(usize, Vec<crate::layout::Field>)> = variants
                    .iter()
                    .enumerate()
                    .filter_map(|(k, (_, fs))| {
                        let hs: Vec<_> = fs.iter().filter(|f| self.cx.tys.has_heap(&f.ty)).cloned().collect();
                        (!hs.is_empty()).then_some((k, hs))
                    })
                    .collect();
                if heapy.is_empty() {
                    return;
                }
                let tag = self.b.load(MType::I32, src, 0);
                let end = self.b.blk("done");
                let mut cases = Vec::new();
                let mut bodies = Vec::new();
                for (k, fs) in heapy {
                    let b = self.b.blk("variant");
                    cases.push((k as i128, b));
                    bodies.push((b, fs));
                }
                self.b.switch(tag, end, &cases);
                for (b, fs) in bodies {
                    self.b.switch_to(b);
                    for f in fs {
                        let h = self.helper_copy(&f.ty, shared);
                        let d = if f.boxed { self.part_put(dst, f.offset(), Own::V(owner), &f.ty) } else { self.part_addr(dst, f.inline(), false) };
                        let s = self.part_addr(src, f.offset(), f.boxed);
                        self.b.call(&h, &[owner, d, s], &[]);
                    }
                    self.b.jump(end, &[]);
                }
                self.b.switch_to(end);
            }
            Shape::Map(k, v) => {
                let hdr = self.b.load(MType::Ptr, src, 0);
                let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let z = self.b.i64(0);
                let none = self.b.icmp(IntCC::Eq, len, z);
                let empty = self.b.blk("empty");
                let have = self.b.blk("have");
                let end = self.b.blk("done");
                self.b.brif(none, empty, &[], have, &[]);
                self.b.switch_to(empty);
                let nul = self.b.null();
                self.b.store(nul, dst, 0);
                self.b.jump(end, &[]);
                self.b.switch_to(have);
                let m = self.map_parts(&k, &v);
                let new = self.b.alloc(owner, 24, 8);
                self.call_rt("x.rt.map_fit", &[owner, new, len, m.size, m.align], &[]);
                self.b.store(new, dst, 0);
                let nd = self.b.load(MType::Ptr, new, 0);
                let od = self.b.load(MType::Ptr, hdr, 0);
                let n = self.b.bin(BinaryOp::Imul, len, m.size);
                self.b.memcpyv(nd, od, n);
                if self.cx.tys.has_heap(&m.pair) {
                    let f = self.helper_copy(&m.pair, shared);
                    self.each(len, |me, i| {
                        let off = me.b.bin(BinaryOp::Imul, i, m.size);
                        let d = me.b.paddv(nd, off);
                        let s = me.b.paddv(od, off);
                        me.b.call(&f, &[owner, d, s], &[]);
                    });
                }
                self.b.store(len, new, 8);
                self.call_rt("x.rt.map_relink", &[new, m.size, m.hash], &[]);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
            }
            _ => {
                if info.size() > 0 {
                    self.b.memcpy(dst, src, info.size());
                }
            }
        }
    }

    // ------------------------------------------------------------ 放掉

    /// 放掉 `at` 处的值在 `owner` 名下的每一块。线名下的值各有自己的一份（存进去时总是深复制），不会放两次。
    pub fn drop_body(&mut self, owner: Value, at: Value, ty: &Ty, local: bool) {
        if self.walk(ty, crate::tree::Walk::Drop(local), owner, at, at) { return }
        let st = self.cx.tys.strip(ty);
        let info = self.cx.tys.info(&st);
        match info.shape.clone() {
            Shape::Str if !local => {
                // 空字符串的地址没有意义。
                let n = self.b.load(MType::I64, at, 8);
                let z = self.b.i64(0);
                let has = self.b.icmp(IntCC::Ne, n, z);
                self.when(has, |me| {
                    let p = me.b.load(MType::Ptr, at, 0);
                    me.b.op0(Op::Host(Host::Free { owner, ptr: p }));
                });
            }
            Shape::List(_) | Shape::Map(..) => {
                let item = match info.shape.clone() {
                    Shape::Map(k, v) => self.map_parts(&k, &v).pair,
                    Shape::List(et) => et.clone(),
                    _ => return,
                };
                let hdr = self.b.load(MType::Ptr, at, 0);
                let nul = self.b.null();
                let has = self.b.icmp(IntCC::Ne, hdr, nul);
                self.when(has, |me| {
                    me.drop_each(owner, hdr, &item, local);
                    let data = me.b.load(MType::Ptr, hdr, 0);
                    me.b.op0(Op::Host(Host::Free { owner, ptr: data }));
                    me.b.op0(Op::Host(Host::Free { owner, ptr: hdr }));
                });
            }
            Shape::Record(fs) => {
                for f in fs {
                    self.drop_field(owner, at, &f, local);
                }
            }
            Shape::Tagged { variants, .. } => {
                let tag = self.b.load(MType::I32, at, 0);
                for (k, (_, fs)) in variants.iter().enumerate() {
                    if fs.iter().any(|f| self.cx.tys.has_heap(&f.ty)) {
                        let kv = self.b.i32(k as i128);
                        let is = self.b.icmp(IntCC::Eq, tag, kv);
                        self.when(is, |me| {
                            for f in fs {
                                me.drop_field(owner, at, f, local);
                            }
                        });
                    }
                }
            }
            _ => {}
        }
    }

    fn drop_field(&mut self, owner: Value, at: Value, f: &crate::layout::Field, local: bool) {
        if self.drop_needed(&f.ty, local) {
            let a = self.part_addr(at, f.offset(), f.boxed);
            let d = self.helper_release(&f.ty, local);
            if f.boxed {
                let null = self.b.null();
                let has = self.b.icmp(IntCC::Ne, a, null);
                self.when(has, |me| {
                    me.b.call(&d, &[owner, a], &[]);
                    me.b.op0(Op::Host(Host::Free { owner, ptr: a }));
                });
            } else {
                self.b.call(&d, &[owner, a], &[]);
            }
        }
    }

    /// 放掉列表或映射（表头 `hdr`）的每一项，表头和数据块不动。
    pub fn drop_each(&mut self, owner: Value, hdr: Value, item: &Ty, local: bool) {
        if !self.drop_needed(item, local) {
            return;
        }
        let d = self.helper_release(item, local);
        let size = self.size(item);
        let n = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
        self.each(n, |me, i| {
            let data = me.b.load(MType::Ptr, hdr, 0);
            let sz = me.b.i64(i128::from(size));
            let off = me.b.bin(BinaryOp::Imul, i, sz);
            let a = me.b.paddv(data, off);
            me.b.call(&d, &[owner, a], &[]);
        });
    }

    /// `cond` 是 1 时执行 `f` 生成的代码。
    pub(crate) fn when(&mut self, cond: Value, f: impl FnOnce(&mut Self)) {
        let yes = self.b.blk("when");
        let end = self.b.blk("after");
        self.b.brif(cond, yes, &[], end, &[]);
        self.b.switch_to(yes);
        f(self);
        self.b.jump(end, &[]);
        self.b.switch_to(end);
    }

    // ------------------------------------------------------------ 相等

    /// `x.eq.T(a, b) -> i8`：`a`、`b` 处的两个值是否相等。
    pub fn helper_eq(&mut self, ty: &Ty) -> String {
        let canon = self.cx.tys.canon(ty);
        let name = format!("x.eq.{}", mangle(&canon));
        if !self.cx.helpers.insert(name.clone()) {
            return name;
        }
        let ty = ty.clone();
        self.sub_fn(&name, FuncKind::Local, vec![MType::Ptr, MType::Ptr], vec![MType::I8], None, move |fl, ps| {
            let r = fl.eq_body(ps[0], ps[1], &ty);
            fl.b.ret(&[r]);
        });
        name
    }

    /// 比较 `a`、`b` 处的两个值。
    fn eq_at(&mut self, a: Value, b: Value, ty: &Ty) -> Value {
        let st = self.cx.tys.strip(ty);
        match (self.repr(&st), &st) {
            (Repr::Zero, _) => self.b.i8(1),
            (Repr::Scalar(_), Ty::List(_) | Ty::Map(..)) => {
                let f = self.helper_eq(&st);
                self.b.call(&f, &[a, b], &[MType::I8])[0]
            }
            (Repr::Scalar(t), _) => {
                let x = self.b.load(t, a, 0);
                let y = self.b.load(t, b, 0);
                if t.is_float() {
                    self.b.op1(Op::Fcmp { cond: FloatCC::Eq, a: x, b: y }, MType::I8)
                } else {
                    self.b.icmp(IntCC::Eq, x, y)
                }
            }
            (Repr::Mem, _) => {
                let f = self.helper_eq(&st);
                self.b.call(&f, &[a, b], &[MType::I8])[0]
            }
        }
    }

    fn eq_body(&mut self, a: Value, b: Value, ty: &Ty) -> Value {
        let st = self.cx.tys.strip(ty);
        let info = self.cx.tys.info(&st);
        match info.shape.clone() {
            Shape::Str => {
                let ap = self.b.load(MType::Ptr, a, 0);
                let an = self.b.load(MType::I64, a, 8);
                let bp = self.b.load(MType::Ptr, b, 0);
                let bn = self.b.load(MType::I64, b, 8);
                self.call_rt("x.rt.str_eq", &[ap, an, bp, bn], &[MType::I8])[0]
            }
            Shape::List(et) => {
                let ha = self.b.load(MType::Ptr, a, 0);
                let hb = self.b.load(MType::Ptr, b, 0);
                let la = self.call_rt("x.rt.list_len", &[ha], &[MType::I64])[0];
                let lb = self.call_rt("x.rt.list_len", &[hb], &[MType::I64])[0];
                let (end, rv) = self.b.block("eq", &[MType::I8]);
                let same_len = self.b.icmp(IntCC::Eq, la, lb);
                let (head, hv) = self.b.block("each", &[MType::I64]);
                let no = self.b.i8(0);
                let z = self.b.i64(0);
                self.b.brif(same_len, head, &[z], end, &[no]);
                self.b.switch_to(head);
                let i = hv[0];
                let more = self.b.icmp(IntCC::Slt, i, la);
                let body = self.b.blk("item");
                let yes = self.b.i8(1);
                self.b.brif(more, body, &[], end, &[yes]);
                self.b.switch_to(body);
                let es = self.size(&et);
                let esv = self.b.i64(i128::from(es));
                let off = self.b.bin(BinaryOp::Imul, i, esv);
                let da = self.b.load(MType::Ptr, ha, 0);
                let db = self.b.load(MType::Ptr, hb, 0);
                let ea = self.b.paddv(da, off);
                let eb = self.b.paddv(db, off);
                let e = self.eq_at(ea, eb, &et);
                let one = self.b.i64(1);
                let i2 = self.b.bin(BinaryOp::Iadd, i, one);
                let no = self.b.i8(0);
                self.b.brif(e, head, &[i2], end, &[no]);
                self.b.switch_to(end);
                rv[0]
            }
            Shape::Record(fs) => {
                let (end, rv) = self.b.block("eq", &[MType::I8]);
                for f in fs {
                    let fa = self.part_addr(a, f.offset(), f.boxed);
                    let fb = self.part_addr(b, f.offset(), f.boxed);
                    let e = self.eq_at(fa, fb, &f.ty);
                    let next = self.b.blk("field");
                    let no = self.b.i8(0);
                    self.b.brif(e, next, &[], end, &[no]);
                    self.b.switch_to(next);
                }
                let yes = self.b.i8(1);
                self.b.jump(end, &[yes]);
                self.b.switch_to(end);
                rv[0]
            }
            Shape::Tagged { variants, .. } => {
                let (end, rv) = self.b.block("eq", &[MType::I8]);
                let ta = self.b.load(MType::I32, a, 0);
                let tb = self.b.load(MType::I32, b, 0);
                let same = self.b.icmp(IntCC::Eq, ta, tb);
                let dispatch = self.b.blk("same_tag");
                let no = self.b.i8(0);
                self.b.brif(same, dispatch, &[], end, &[no]);
                self.b.switch_to(dispatch);
                let mut cases = Vec::new();
                let mut bodies = Vec::new();
                for (k, (_, fs)) in variants.iter().enumerate() {
                    if fs.is_empty() {
                        continue;
                    }
                    let b = self.b.blk("variant");
                    cases.push((k as i128, b));
                    bodies.push((b, fs.clone()));
                }
                let all_same = self.b.blk("no_data");
                self.b.switch(ta, all_same, &cases);
                self.b.switch_to(all_same);
                let yes = self.b.i8(1);
                self.b.jump(end, &[yes]);
                for (blk, fs) in bodies {
                    self.b.switch_to(blk);
                    for f in fs {
                        let fa = self.part_addr(a, f.offset(), f.boxed);
                        let fb = self.part_addr(b, f.offset(), f.boxed);
                        let e = self.eq_at(fa, fb, &f.ty);
                        let next = self.b.blk("field");
                        let no = self.b.i8(0);
                        self.b.brif(e, next, &[], end, &[no]);
                        self.b.switch_to(next);
                    }
                    let yes = self.b.i8(1);
                    self.b.jump(end, &[yes]);
                }
                self.b.switch_to(end);
                rv[0]
            }
            // 项数相同，并且 `a` 的每一项在 `b` 里都有同样的键和值；和插入的先后无关。
            Shape::Map(k, v) => {
                let ha = self.b.load(MType::Ptr, a, 0);
                let hb = self.b.load(MType::Ptr, b, 0);
                let la = self.call_rt("x.rt.list_len", &[ha], &[MType::I64])[0];
                let lb = self.call_rt("x.rt.list_len", &[hb], &[MType::I64])[0];
                let m = self.map_parts(&k, &v);
                let eq = self.map_eq(&k);
                let (end, rv) = self.b.block("eq", &[MType::I8]);
                let same_len = self.b.icmp(IntCC::Eq, la, lb);
                let (head, hv) = self.b.block("each", &[MType::I64]);
                let no = self.b.i8(0);
                let yes = self.b.i8(1);
                let one = self.b.i64(1);
                let z = self.b.i64(0);
                self.b.brif(same_len, head, &[z], end, &[no]);
                self.b.switch_to(head);
                let i = hv[0];
                let more = self.b.icmp(IntCC::Slt, i, la);
                let body = self.b.blk("item");
                self.b.brif(more, body, &[], end, &[yes]);
                self.b.switch_to(body);
                let da = self.b.load(MType::Ptr, ha, 0);
                let off = self.b.bin(BinaryOp::Imul, i, m.size);
                let ea = self.b.paddv(da, off);
                let j = self.call_rt("x.rt.map_find", &[hb, ea, m.size, eq, m.hash], &[MType::I64])[0];
                let has = self.b.icmp(IntCC::Sge, j, z);
                let both = self.b.blk("both");
                self.b.brif(has, both, &[], end, &[no]);
                self.b.switch_to(both);
                let db = self.b.load(MType::Ptr, hb, 0);
                let off = self.b.bin(BinaryOp::Imul, j, m.size);
                let eb = self.b.paddv(db, off);
                let va = self.b.padd(ea, m.value as i64);
                let vb = self.b.padd(eb, m.value as i64);
                let e = self.eq_at(va, vb, &v);
                let i2 = self.b.bin(BinaryOp::Iadd, i, one);
                self.b.brif(e, head, &[i2], end, &[no]);
                self.b.switch_to(end);
                rv[0]
            }
            _ => self.eq_at(a, b, &st),
        }
    }

    // ------------------------------------------------------------ 映射与排序

    /// 映射的一项的布局，以及按键的类型生成的散列函数的地址（rt.xir 里 `map_*` 的参数）。
    pub fn map_parts(&mut self, k: &Ty, v: &Ty) -> MapParts {
        let pair = Ty::Anon(vec![("key".into(), k.clone()), ("value".into(), v.clone())]);
        let info = self.cx.tys.info(&pair);
        let value = match &info.shape {
            Shape::Record(fs) => fs[1].inline(),
            _ => 0,
        };
        let size = self.b.i64(i128::from(info.size()));
        let align = self.b.i64(i128::from(info.align()));
        let f = self.helper_hash(k);
        let hash = self.b.func_addr(&f);
        MapParts { pair, size, align, value, hash }
    }

    /// 比较两个键的函数的地址。
    pub fn map_eq(&mut self, k: &Ty) -> Value {
        let f = self.helper_eq(k);
        self.b.func_addr(&f)
    }

    /// `i` 从 0 到 `n - 1`，每次执行 `f` 生成的代码（里面不能等待）。
    pub fn each(&mut self, n: Value, f: impl FnOnce(&mut Self, Value)) {
        let (head, hv) = self.b.block("each", &[MType::I64]);
        let body = self.b.blk("item");
        let end = self.b.blk("each_done");
        let z = self.b.i64(0);
        self.b.jump(head, &[z]);
        self.b.switch_to(head);
        let i = hv[0];
        let c = self.b.icmp(IntCC::Slt, i, n);
        self.b.brif(c, body, &[], end, &[]);
        self.b.switch_to(body);
        f(self, i);
        let one = self.b.i64(1);
        let i2 = self.b.bin(BinaryOp::Iadd, i, one);
        self.b.jump(head, &[i2]);
        self.b.switch_to(end);
    }

    /// `x.hash.T(a, h) -> i64`：把 `a` 处的值混进散列 `h`。相等的值散列相同。
    fn helper_hash(&mut self, ty: &Ty) -> String {
        let canon = self.cx.tys.canon(ty);
        let name = format!("x.hash.{}", mangle(&canon));
        if !self.cx.helpers.insert(name.clone()) {
            return name;
        }
        let ty = ty.clone();
        self.sub_fn(&name, FuncKind::Local, vec![MType::Ptr, MType::I64], vec![MType::I64], None, move |fl, ps| {
            let r = fl.hash_at(ps[0], ps[1], &ty);
            fl.b.ret(&[r]);
        });
        name
    }

    fn hash_field(&mut self, a: Value, h: Value, f: &crate::layout::Field) -> Value {
        if !f.boxed { return self.hash_at(a, h, &f.ty) }
        let name = self.helper_hash(&f.ty);
        self.b.call(&name, &[a, h], &[MType::I64])[0]
    }

    fn hash_at(&mut self, a: Value, h: Value, ty: &Ty) -> Value {
        let st = self.cx.tys.strip(ty);
        let info = self.cx.tys.info(&st);
        match (info.shape.clone(), self.repr(&st)) {
            (Shape::Str, _) => {
                let p = self.b.load(MType::Ptr, a, 0);
                let n = self.b.load(MType::I64, a, 8);
                self.call_rt("x.rt.hash_str", &[p, n, h], &[MType::I64])[0]
            }
            (Shape::Record(fs), _) => {
                let mut h = h;
                for f in fs {
                    let fa = self.part_addr(a, f.offset(), f.boxed);
                    h = self.hash_field(fa, h, &f);
                }
                h
            }
            (Shape::Tagged { variants, .. }, _) => {
                let tag = self.b.load(MType::I32, a, 0);
                let t = self.b.conv(ConvertOp::Uext, MType::I64, tag);
                let h = self.call_rt("x.rt.hash_mix", &[h, t], &[MType::I64])[0];
                let (end, rv) = self.b.block("hashed", &[MType::I64]);
                let plain = self.b.blk("no_data");
                let mut cases = Vec::new();
                let mut bodies = Vec::new();
                for (k, (_, fs)) in variants.iter().enumerate() {
                    if !fs.is_empty() {
                        let b = self.b.blk("variant");
                        cases.push((k as i128, b));
                        bodies.push((b, fs.clone()));
                    }
                }
                self.b.switch(tag, plain, &cases);
                self.b.switch_to(plain);
                self.b.jump(end, &[h]);
                for (blk, fs) in bodies {
                    self.b.switch_to(blk);
                    let mut x = h;
                    for f in fs {
                        let fa = self.part_addr(a, f.offset(), f.boxed);
                        x = self.hash_field(fa, x, &f);
                    }
                    self.b.jump(end, &[x]);
                }
                self.b.switch_to(end);
                rv[0]
            }
            (_, Repr::Scalar(t)) => {
                let x = self.b.load(t, a, 0);
                let x = if t == MType::I64 { x } else { self.b.conv(ConvertOp::Uext, MType::I64, x) };
                self.call_rt("x.rt.hash_mix", &[h, x], &[MType::I64])[0]
            }
            _ => h,
        }
    }

    // 先登记再生成函数体，递归列表中的同类型只会生成一次。
    pub(crate) fn helper_cmp(&mut self, ty: &Ty) -> String {
        let name = format!("x.cmp.{}", mangle(&self.cx.tys.canon(ty)));
        if self.cx.helpers.insert(name.clone()) {
            let ty = ty.clone();
            self.sub_fn(&name, FuncKind::Local, vec![MType::Ptr, MType::Ptr], vec![MType::I32], None, move |fl, ps| {
                fl.cmp_body(ps[0], ps[1], &ty);
            });
        }
        name
    }

    fn cmp_sign(&mut self, gt: Value, lt: Value) -> Value {
        let hi = self.b.conv(ConvertOp::Uext, MType::I32, gt);
        let lo = self.b.conv(ConvertOp::Uext, MType::I32, lt);
        self.b.bin(BinaryOp::Isub, hi, lo)
    }

    fn cmp_int(&mut self, a: Value, b: Value, signed: bool) -> Value {
        let gt = self.b.icmp(if signed { IntCC::Sgt } else { IntCC::Ugt }, a, b);
        let lt = self.b.icmp(if signed { IntCC::Slt } else { IntCC::Ult }, a, b);
        self.cmp_sign(gt, lt)
    }

    fn cmp_next(&mut self, cmp: Value) {
        let z = self.b.i32(0);
        let same = self.b.icmp(IntCC::Eq, cmp, z);
        let next = self.b.blk("same");
        let done = self.b.blk("different");
        self.b.brif(same, next, &[], done, &[]);
        self.b.switch_to(done);
        self.b.ret(&[cmp]);
        self.b.switch_to(next);
    }

    fn cmp_at(&mut self, a: Value, b: Value, ty: &Ty) {
        let st = self.cx.tys.strip(ty);
        let f = self.helper_cmp(&st);
        let cmp = self.b.call(&f, &[a, b], &[MType::I32])[0];
        self.cmp_next(cmp);
    }

    fn cmp_fields(&mut self, a: Value, b: Value, fs: &[crate::layout::Field]) {
        for f in fs {
            let x = self.part_addr(a, f.offset(), f.boxed);
            let y = self.part_addr(b, f.offset(), f.boxed);
            self.cmp_at(x, y, &f.ty);
        }
        let z = self.b.i32(0);
        self.b.ret(&[z]);
    }

    fn cmp_body(&mut self, a: Value, b: Value, ty: &Ty) {
        let info = self.cx.tys.info(ty);
        match &info.shape {
            Shape::Record(fs) => self.cmp_fields(a, b, fs),
            Shape::Tagged { variants, .. } => {
                let x = self.b.load(MType::I32, a, 0);
                let y = self.b.load(MType::I32, b, 0);
                let cmp = self.cmp_int(x, y, false);
                self.cmp_next(cmp);
                let cases: Vec<_> = variants.iter().enumerate().filter(|(_, (_, fs))| !fs.is_empty())
                    .map(|(k, _)| (k as i128, self.b.blk("case"))).collect();
                let empty = self.b.blk("empty");
                self.b.switch(x, empty, &cases);
                self.b.switch_to(empty);
                self.cmp_fields(a, b, &[]);
                for (k, block) in cases {
                    self.b.switch_to(block);
                    self.cmp_fields(a, b, &variants[k as usize].1);
                }
            }
            Shape::List(et) => {
                let x = self.b.load(MType::Ptr, a, 0);
                let y = self.b.load(MType::Ptr, b, 0);
                let m = self.call_rt("x.rt.list_len", &[x], &[MType::I64])[0];
                let n = self.call_rt("x.rt.list_len", &[y], &[MType::I64])[0];
                let shorter = self.b.icmp(IntCC::Slt, m, n);
                let limit = self.b.select(shorter, m, n);
                let (head, args) = self.b.block("each", &[MType::I64]);
                let zero = self.b.i64(0);
                self.b.jump(head, &[zero]);
                self.b.switch_to(head);
                let more = self.b.icmp(IntCC::Slt, args[0], limit);
                let item = self.b.blk("item");
                let end = self.b.blk("length");
                self.b.brif(more, item, &[], end, &[]);
                self.b.switch_to(item);
                let size = self.size(et);
                let step = self.b.i64(i128::from(size));
                let off = self.b.bin(BinaryOp::Imul, args[0], step);
                let dx = self.b.load(MType::Ptr, x, 0);
                let dy = self.b.load(MType::Ptr, y, 0);
                let px = self.b.paddv(dx, off);
                let py = self.b.paddv(dy, off);
                self.cmp_at(px, py, et);
                let one = self.b.i64(1);
                let i = self.b.bin(BinaryOp::Iadd, args[0], one);
                self.b.jump(head, &[i]);
                self.b.switch_to(end);
                let cmp = self.cmp_int(m, n, true);
                self.b.ret(&[cmp]);
            }
            Shape::Str => {
                let x = self.b.load(MType::Ptr, a, 0);
                let m = self.b.load(MType::I64, a, 8);
                let y = self.b.load(MType::Ptr, b, 0);
                let n = self.b.load(MType::I64, b, 8);
                let cmp = self.call_rt("x.rt.str_cmp", &[x, m, y, n], &[MType::I32])[0];
                self.b.ret(&[cmp]);
            }
            _ => {
                let Repr::Scalar(mt) = info.repr else { unreachable!("没有 Order 的类型") };
                let x = self.b.load(mt, a, 0);
                let y = self.b.load(mt, b, 0);
                let cmp = if mt.is_float() {
                    let gt = self.b.op1(Op::Fcmp { cond: FloatCC::Gt, a: x, b: y }, MType::I8);
                    let lt = self.b.op1(Op::Fcmp { cond: FloatCC::Lt, a: x, b: y }, MType::I8);
                    let cmp = self.cmp_sign(gt, lt);
                    self.cmp_next(cmp);
                    let nx = self.b.op1(Op::Fcmp { cond: FloatCC::Ne, a: x, b: x }, MType::I8);
                    let ny = self.b.op1(Op::Fcmp { cond: FloatCC::Ne, a: y, b: y }, MType::I8);
                    self.cmp_sign(nx, ny)
                } else {
                    let signed = match ty { Ty::Int(k) => k.signed(), Ty::Char | Ty::Bool => false, _ => true };
                    self.cmp_int(x, y, signed)
                };
                self.b.ret(&[cmp]);
            }
        }
    }

    /// `x.lt.T(a, b) -> i8`：`a` 处的值是否小于 `b` 处的（`List.sorted`）。
    pub fn helper_lt(&mut self, ty: &Ty) -> String {
        let canon = self.cx.tys.canon(ty);
        let name = format!("x.lt.{}", mangle(&canon));
        if !self.cx.helpers.insert(name.clone()) {
            return name;
        }
        let ty = ty.clone();
        self.sub_fn(&name, FuncKind::Local, vec![MType::Ptr, MType::Ptr], vec![MType::I8], None, move |fl, ps| {
            let st = fl.cx.tys.strip(&ty);
            let (a, b) = (fl.load_val(ps[0], &st), fl.load_val(ps[1], &st));
            let r = fl.order(x_syntax::ast::BinOp::Lt, a, b, &st);
            fl.b.ret(&[r]);
        });
        name
    }

    // ------------------------------------------------------------ 格式化

    /// `x.fmt.T(owner, sb, a)`：把 `a` 处的值的文字追加到构造器 `sb`。
    pub fn helper_fmt(&mut self, ty: &Ty) -> String {
        let canon = self.cx.tys.canon(ty);
        let name = format!("x.fmt.{}", mangle(&canon));
        if !self.cx.helpers.insert(name.clone()) {
            return name;
        }
        let ty = ty.clone();
        self.sub_fn(&name, FuncKind::Local, vec![MType::Ptr, MType::Ptr, MType::Ptr], vec![], Some(0), move |fl, ps| {
            fl.fmt_body(ps[0], ps[1], ps[2], &ty);
            fl.b.ret(&[]);
        });
        name
    }

    pub fn push_text(&mut self, owner: Value, sb: Value, s: &str) {
        let (p, n) = self.text(s);
        self.call_rt("x.rt.sb_push", &[owner, sb, p, n], &[]);
    }

    /// 容器里的一个元素：字符串加引号，其余同插值。
    fn fmt_elem(&mut self, owner: Value, sb: Value, a: Value, ty: &Ty) {
        let st = self.cx.tys.strip(ty);
        if matches!(st, Ty::Str) {
            self.push_text(owner, sb, "\"");
            self.fmt_append(owner, sb, Val::M(a), &st);
            self.push_text(owner, sb, "\"");
            return;
        }
        let v = self.load_val(a, &st);
        self.fmt_append(owner, sb, v, &st);
    }

    fn fmt_body(&mut self, owner: Value, sb: Value, a: Value, ty: &Ty) {
        let st = self.cx.tys.strip(ty);
        let info = self.cx.tys.info(&st);
        match info.shape.clone() {
            Shape::List(et) => {
                self.push_text(owner, sb, "[");
                let hdr = self.b.load(MType::Ptr, a, 0);
                let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let (head, hv) = self.b.block("each", &[MType::I64]);
                let body = self.b.blk("item");
                let sep = self.b.blk("sep");
                let elem = self.b.blk("elem");
                let end = self.b.blk("done");
                let z = self.b.i64(0);
                self.b.jump(head, &[z]);
                self.b.switch_to(head);
                let i = hv[0];
                let more = self.b.icmp(IntCC::Slt, i, len);
                self.b.brif(more, body, &[], end, &[]);
                self.b.switch_to(body);
                let z = self.b.i64(0);
                let first = self.b.icmp(IntCC::Eq, i, z);
                self.b.brif(first, elem, &[], sep, &[]);
                self.b.switch_to(sep);
                self.push_text(owner, sb, ", ");
                self.b.jump(elem, &[]);
                self.b.switch_to(elem);
                let es = self.size(&et);
                let esv = self.b.i64(i128::from(es));
                let off = self.b.bin(BinaryOp::Imul, i, esv);
                let d = self.b.load(MType::Ptr, hdr, 0);
                let ea = self.b.paddv(d, off);
                self.fmt_elem(owner, sb, ea, &et);
                let one = self.b.i64(1);
                let i2 = self.b.bin(BinaryOp::Iadd, i, one);
                self.b.jump(head, &[i2]);
                self.b.switch_to(end);
                self.push_text(owner, sb, "]");
            }
            Shape::Record(fs) => {
                let head = match &st {
                    Ty::Adt(id, _) => format!("{} {{ ", id.name),
                    _ => "{ ".to_string(),
                };
                self.push_text(owner, sb, &head);
                for (k, f) in fs.iter().enumerate() {
                    let pre = if k == 0 { format!("{}: ", f.name) } else { format!(", {}: ", f.name) };
                    self.push_text(owner, sb, &pre);
                    let fa = self.part_addr(a, f.offset(), f.boxed);
                    self.fmt_elem(owner, sb, fa, &f.ty);
                }
                self.push_text(owner, sb, " }");
            }
            Shape::Tagged { variants, .. } => {
                let union = matches!(st, Ty::Union(_));
                let tag = self.b.load(MType::I32, a, 0);
                let end = self.b.blk("done");
                let mut cases = Vec::new();
                let mut bodies = Vec::new();
                for (k, (n, fs)) in variants.iter().enumerate() {
                    let b = self.b.blk("variant");
                    cases.push((k as i128, b));
                    bodies.push((b, n.clone(), fs.clone()));
                }
                let dflt = bodies.last().map(|x| x.0).unwrap_or(end);
                let cases = if cases.is_empty() { cases } else { cases[..cases.len() - 1].to_vec() };
                self.b.switch(tag, dflt, &cases);
                for (b, n, fs) in bodies {
                    self.b.switch_to(b);
                    if union {
                        // 并集的成员：直接写出成员的值。
                        if let Some(f) = fs.first() {
                            let fa = self.part_addr(a, f.offset(), f.boxed);
                            let v = self.load_val(fa, &f.ty);
                            self.fmt_append(owner, sb, v, &f.ty);
                        }
                    } else {
                        self.push_text(owner, sb, &n);
                        if !fs.is_empty() {
                            self.push_text(owner, sb, "(");
                            for (k, f) in fs.iter().enumerate() {
                                if k > 0 {
                                    self.push_text(owner, sb, ", ");
                                }
                                let fa = self.part_addr(a, f.offset(), f.boxed);
                                self.fmt_elem(owner, sb, fa, &f.ty);
                            }
                            self.push_text(owner, sb, ")");
                        }
                    }
                    self.b.jump(end, &[]);
                }
                self.b.switch_to(end);
            }
            Shape::Map(k, v) => {
                self.push_text(owner, sb, "{");
                let hdr = self.b.load(MType::Ptr, a, 0);
                let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let m = self.map_parts(&k, &v);
                self.each(len, |me, i| {
                    let z = me.b.i64(0);
                    let first = me.b.icmp(IntCC::Eq, i, z);
                    let sep = me.b.blk("sep");
                    let elem = me.b.blk("elem");
                    me.b.brif(first, elem, &[], sep, &[]);
                    me.b.switch_to(sep);
                    me.push_text(owner, sb, ", ");
                    me.b.jump(elem, &[]);
                    me.b.switch_to(elem);
                    let d = me.b.load(MType::Ptr, hdr, 0);
                    let off = me.b.bin(BinaryOp::Imul, i, m.size);
                    let ka = me.b.paddv(d, off);
                    me.fmt_elem(owner, sb, ka, &k);
                    me.push_text(owner, sb, ": ");
                    let va = me.b.padd(ka, m.value as i64);
                    me.fmt_elem(owner, sb, va, &v);
                });
                self.push_text(owner, sb, "}");
            }
            _ => {
                let v = self.load_val(a, &st);
                self.fmt_append(owner, sb, v, &st);
            }
        }
    }
}
