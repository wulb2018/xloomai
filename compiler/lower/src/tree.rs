//! 含盒子的强连通分量共用一个循环。内联部分当场走完，子盒子和容器的数据块留待稍后。
//! 决不能把指向即将释放的父盒子内部的地址压进表里。

use std::collections::{HashMap, HashSet};

use x_sema::ty::Ty;
use x_xir::{BinaryOp, FuncKind, Host, IntCC, MType, Op, Value};

use crate::body::{Fl, Own};
use crate::layout::{mangle, Field, Shape};

#[derive(Clone, Copy)]
pub(crate) enum Walk {
    Copy(bool), // keep
    Drop(bool), // 只放局部独占的部分
}

impl<'x, 'a, 'c, 'w> Fl<'x, 'a, 'c, 'w> {
    /// 正向可达的图里，反向能走回起点的就是同一分量。这里要跟到容器的项。
    fn group(&mut self, root: &Ty) -> Vec<Ty> {
        let mut back: HashMap<Ty, Vec<Ty>> = HashMap::new();
        let mut todo = vec![root.clone()];
        let mut visited = HashSet::new();
        while let Some(t) = todo.pop() {
            if !visited.insert(t.clone()) { continue }
            let info = self.cx.tys.info(&t);
            let mut edge = |x: &Ty| {
                let x = self.cx.tys.strip(x);
                back.entry(x.clone()).or_default().push(t.clone());
                todo.push(x);
            };
            match &info.shape {
                Shape::Record(fs) => fs.iter().for_each(|f| edge(&f.ty)),
                Shape::Tagged { variants, .. } => variants.iter().flat_map(|(_, fs)| fs).for_each(|f| edge(&f.ty)),
                Shape::List(x) => edge(x),
                Shape::Map(k, v) => { edge(k); edge(v); }
                _ => {}
            }
        }
        todo.push(root.clone());
        let mut group = Vec::new();
        while let Some(t) = todo.pop() {
            if let Some(from) = back.remove(&t) {
                group.push(t);
                todo.extend(from);
            }
        }
        if !group.iter().any(|x| self.cx.tys.q.boxed(x)) { return Vec::new() }
        group.sort_by_cached_key(|t| self.cx.tys.canon(t));
        group
    }

    pub(crate) fn walk(&mut self, ty: &Ty, op: Walk, owner: Value, src: Value, dst: Value) -> bool {
        let root = self.cx.tys.strip(ty);
        let group = self.group(&root);
        let Some(id) = group.iter().position(|x| *x == root) else { return false };
        let how = match op {
            Walk::Copy(false) => "clone",
            Walk::Copy(true) => "keep",
            Walk::Drop(false) => "drop",
            Walk::Drop(true) => "free",
        };
        let name = format!("x.walk.{how}.{}", mangle(&self.cx.tys.canon(&group[0])));
        if self.cx.helpers.insert(name.clone()) {
            let args = vec![MType::Ptr, MType::I64, MType::Ptr, MType::Ptr];
            self.sub_fn(&name, FuncKind::Local, args, vec![], Some(0), move |fl, ps| {
                let jobs = group.iter().cloned().map(|t| (t, 0, false)).collect();
                let tmp = fl.b.host1(Host::OwnerCall);
                let stack = fl.b.slot(24, 8);
                // 只有一个待办项时直接留在当前栈帧，第二项才申请 64 项的表。
                let buffer = fl.b.slot(32, 8);
                let cap = fl.b.i64(1);
                fl.b.store(buffer, stack, 0);
                fl.b.store(cap, stack, 16);
                Walker { op, owner: ps[0], tmp, stack, group, jobs }.run(fl, ps);
            });
        }
        let tag = self.b.i64(id as i128);
        self.b.call(&name, &[owner, tag, src, dst], &[]);
        true
    }
}

struct Walker {
    op: Walk,
    owner: Value,
    tmp: Value,
    stack: Value,
    group: Vec<Ty>,
    // 类型、连续项的步长（0 表示单项）、用完后是否回收这个盒子。
    jobs: Vec<(Ty, u64, bool)>,
}

impl Walker {
    fn push(&mut self, fl: &mut Fl, job: (Ty, u64, bool), a: Value, b: Value, n: Value) {
        let i = self.jobs.iter().position(|j| *j == job).unwrap_or_else(|| {
            self.jobs.push(job);
            self.jobs.len() - 1
        });
        let k = fl.b.i64(i as i128);
        fl.call_rt("x.rt.enqueue", &[self.tmp, self.stack, k, a, b, n], &[]);
    }

    fn run(&mut self, fl: &mut Fl, ps: &[Value]) {
        let one = fl.b.i64(1);
        fl.call_rt("x.rt.enqueue", &[self.tmp, self.stack, ps[1], ps[2], ps[3], one], &[]);
        let head = fl.b.blk("next");
        let pop = fl.b.blk("pop");
        let end = fl.b.blk("done");
        fl.b.jump(head, &[]);
        fl.b.switch_to(head);
        let data = fl.b.load(MType::Ptr, self.stack, 0);
        let len = fl.b.load(MType::I64, self.stack, 8);
        let zero = fl.b.i64(0);
        let more = fl.b.icmp(IntCC::Ne, len, zero);
        fl.b.brif(more, pop, &[], end, &[]);
        fl.b.switch_to(pop);
        let j = fl.b.bin(BinaryOp::Isub, len, one);
        fl.b.store(j, self.stack, 8);
        let size = fl.b.i64(32);
        let off = fl.b.bin(BinaryOp::Imul, j, size);
        let slot = fl.b.paddv(data, off);
        let k = fl.b.load(MType::I64, slot, 0);
        let a = fl.b.load(MType::Ptr, slot, 8);
        let b = fl.b.load(MType::Ptr, slot, 16);
        let n = fl.b.load(MType::I64, slot, 24);
        let mut cases = Vec::new();
        // 生成分支时可能发现新步长或待释放的块，最后补 switch。
        while cases.len() < self.jobs.len() {
            let job = self.jobs[cases.len()].clone();
            let block = fl.b.blk("kind");
            cases.push((cases.len() as i128, block));
            fl.b.pin(block);
            fl.b.switch_to(block);
            if job.1 > 0 {
                let rest = fl.b.icmp(IntCC::Sgt, n, one);
                fl.when(rest, |f| {
                    let x = f.b.padd(a, job.1 as i64);
                    let y = if matches!(self.op, Walk::Copy(_)) { f.b.padd(b, job.1 as i64) } else { b };
                    let count = f.b.bin(BinaryOp::Isub, n, one);
                    self.push(f, job.clone(), x, y, count);
                });
            }
            if job.0 != Ty::Unit {
                self.value(fl, &job.0, a, b);
            }
            if job.2 { fl.b.op0(Op::Host(Host::Free { owner: self.owner, ptr: a })); }
            fl.b.jump(head, &[]);
        }
        fl.b.set_entry_switch(pop, k, end, &cases);
        fl.b.switch_to(end);
        let cap = fl.b.load(MType::I64, self.stack, 16);
        let heap = fl.b.icmp(IntCC::Ne, cap, one);
        fl.when(heap, |f| f.b.op0(Op::Host(Host::Free { owner: self.tmp, ptr: data })));
        fl.b.ret(&[]);
    }

    fn value(&mut self, fl: &mut Fl, ty: &Ty, a: Value, b: Value) {
        if !self.group.contains(ty) {
            match self.op {
                Walk::Copy(keep) => {
                    let f = fl.helper_copy(ty, keep);
                    fl.b.call(&f, &[self.owner, b, a], &[]);
                }
                Walk::Drop(local) => {
                    let f = fl.helper_release(ty, local);
                    fl.b.call(&f, &[self.owner, a], &[]);
                }
            }
            return;
        }
        let info = fl.cx.tys.info(ty);
        if matches!(self.op, Walk::Copy(_)) {
            fl.b.memcpy(b, a, info.size());
        }
        match &info.shape {
            Shape::Record(fs) => self.fields(fl, fs, a, b),
            Shape::Tagged { variants, .. } => {
                let tag = fl.b.load(MType::I32, a, 0);
                for (i, (_, fs)) in variants.iter().enumerate().filter(|(_, (_, fs))| !fs.is_empty()) {
                    let num = fl.b.i32(i as i128);
                    let yes = fl.b.icmp(IntCC::Eq, tag, num);
                    fl.when(yes, |f| self.fields(f, fs, a, b));
                }
            }
            Shape::List(_) | Shape::Map(..) => {
                let h = fl.b.load(MType::Ptr, a, 0);
                let nil = fl.b.null();
                let has = fl.b.icmp(IntCC::Ne, h, nil);
                fl.when(has, |f| self.collection(f, &info.shape, h, b));
            }
            _ => unreachable!("a recursive value is a record, a variant or a collection"),
        }
    }

    fn fields(&mut self, fl: &mut Fl, fields: &[Field], a: Value, b: Value) {
        for field in fields {
            let local = matches!(self.op, Walk::Drop(true));
            if !fl.drop_needed(&field.ty, local) { continue }
            let t = fl.cx.tys.strip(&field.ty);
            let src = fl.part_addr(a, field.offset(), field.boxed);
            let copying = matches!(self.op, Walk::Copy(_));
            let dst = if copying { fl.part_put(b, field.offset(), Own::V(self.owner), &field.ty) } else { b };
            if !field.boxed {
                self.value(fl, &t, src, dst);
            } else if copying {
                let one = fl.b.i64(1);
                self.push(fl, (t, 0, false), src, dst, one);
            } else {
                let null = fl.b.null();
                let has = fl.b.icmp(IntCC::Ne, src, null);
                fl.when(has, |f| {
                    let one = f.b.i64(1);
                    self.push(f, (t, 0, true), src, dst, one);
                });
            }
        }
    }

    fn collection(&mut self, fl: &mut Fl, shape: &Shape, h: Value, b: Value) {
        let len = fl.b.load(MType::I64, h, 8);
        let old = fl.b.load(MType::Ptr, h, 0);
        let (item, map) = match shape {
            Shape::List(t) => (t.clone(), None),
            Shape::Map(k, v) => {
                let m = fl.map_parts(k, v);
                (m.pair, Some(m.hash))
            }
            _ => unreachable!(),
        };
        let info = fl.cx.tys.info(&item);
        let dst = match self.op {
            Walk::Copy(_) => {
                let size = fl.b.i64(i128::from(info.size()));
                let align = fl.b.i64(i128::from(info.align()));
                let header = if map.is_some() {
                    let new = fl.b.alloc(self.owner, 24, 8);
                    fl.call_rt("x.rt.map_fit", &[self.owner, new, len, size, align], &[]);
                    fl.b.store(len, new, 8);
                    new
                } else {
                    fl.call_rt("x.rt.list_new", &[self.owner, len, size, align], &[MType::Ptr])[0]
                };
                fl.b.store(header, b, 0);
                let data = fl.b.load(MType::Ptr, header, 0);
                let n = fl.b.bin(BinaryOp::Imul, len, size);
                fl.b.memcpyv(data, old, n);
                if let Some(hash) = map {
                    fl.call_rt("x.rt.map_relink", &[header, size, hash], &[]);
                }
                data
            }
            Walk::Drop(_) => {
                // 后进先出。全部项都处理完毕才放掉数据块。
                let one = fl.b.i64(1);
                self.push(fl, (Ty::Unit, 0, true), old, b, one);
                fl.b.op0(Op::Host(Host::Free { owner: self.owner, ptr: h }));
                b
            }
        };
        let zero = fl.b.i64(0);
        let more = fl.b.icmp(IntCC::Ne, len, zero);
        fl.when(more, |f| {
            let mut schedule = |ty: &Ty, offset: u64| {
                if !f.drop_needed(ty, matches!(self.op, Walk::Drop(true))) { return }
                let src = f.b.padd(old, offset as i64);
                let out = if matches!(self.op, Walk::Copy(_)) { f.b.padd(dst, offset as i64) } else { dst };
                let ty = f.cx.tys.strip(ty);
                self.push(f, (ty, info.size(), false), src, out, len);
            };
            if let (Some(_), Shape::Record(fs)) = (map, &info.shape) {
                for part in fs { schedule(&part.ty, part.inline()); }
            } else {
                schedule(&item, 0);
            }
        });
    }
}
