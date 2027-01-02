//! 内存什么时候放掉（spec/xir.md 7.1，v0.2）。
//!
//! - 循环的每一轮有自己的临时主人：进入循环时 `host.owner_enter`，每一轮开头 `host.owner_next` 清空，离开时
//!   `host.owner_leave`。宿主把它当作这次激活当前的临时主人，所以循环里调用的函数、别的线交来的结果也都算在这一轮里。
//!   要带出这一轮的值（写进循环外面的变量、返回值、`?` 传出的错误）先在外面的主人名下留一份。
//! - 改线的字段时，换下来的内容用 `host.free` 放掉。宿主等当时已经开始的激活都结束才回收，所以手里的旧值照样能读。
//! - 一直不结束的激活（常驻工具、`during`）在循环每一轮的开头用 `host.fresh` 重新算作刚开始。
//!   这时手里不能有指向线的内存的值：进入循环以前先把看得见的名字各留一份自己的。

use std::collections::{HashMap, HashSet};

use x_sema::ty::Ty;
use x_syntax::ast::{Block, Expr};
use x_xir::{Func, Host, IntCC, MType, Op, Unit, Value};

use crate::body::{Bind, Fl, Local, Own, PlaceV, TryMode, Val, V};

/// 正在降级的一层循环。
pub struct Round {
    /// 循环外面的主人。
    pub outer: Value,
    /// 这一层的主人。
    pub id: Value,
    was: Own,
}

/// 降级完的一层循环，收尾时看它用不用得着自己的主人（[`tidy`]）。
pub struct Loop {
    func: String,
    id: Value,
    outer: Value,
    blocks: HashSet<String>,
}

impl<'x, 'a, 'c, 'w> Fl<'x, 'a, 'c, 'w> {
    // ------------------------------------------------------------ 循环

    /// 进入循环，在跳到循环开头以前调用。
    pub fn enter_round(&mut self) {
        if self.cx.v2 {
            let outer = self.owner();
            let id = self.b.host1(Host::OwnerEnter);
            self.rounds.push(Round { outer, id, was: self.own });
            self.own = Own::Call;
        }
    }

    /// 一轮开头：上一轮的临时值都放掉。
    pub fn next_round(&mut self, fresh: bool) {
        if let Some(id) = self.rounds.last().map(|r| r.id) {
            self.b.op0(Op::Host(Host::OwnerNext { owner: id }));
            if fresh {
                self.b.op0(Op::Host(Host::Fresh));
            }
        }
    }

    /// 离开循环，当前块是循环的出口。`from`：循环里的第一个块（出口不算在内）。
    pub fn leave_round(&mut self, from: usize) {
        if let Some(r) = self.rounds.pop() {
            self.own = r.was;
            self.b.op0(Op::Host(Host::OwnerLeave { owner: r.id }));
            let blocks = self.b.blocks[from..].iter().map(|b| b.name.clone()).collect();
            self.cx.loops.push(Loop { func: self.b.name.clone(), id: r.id, outer: r.outer, blocks });
        }
    }

    /// 从循环里直接离开，回到第 `depth` 层循环的外面（`return`、`?`、`require` 失败）。
    pub fn quit_rounds(&mut self, depth: usize) {
        if let Some(id) = self.rounds.get(depth).map(|r| r.id) {
            self.b.op0(Op::Host(Host::OwnerLeave { owner: id }));
        }
    }

    /// 同 [`Self::quit_rounds`]，离开全部的循环，先把 `v` 留在外面。
    pub fn carry_out(&mut self, v: Val, ty: &Ty) -> Val {
        let Some(outer) = self.rounds.first().map(|r| r.outer) else { return v };
        let v = self.keep_val(outer, v, ty);
        self.quit_rounds(0);
        v
    }

    /// 声明时在第 `level` 层循环里的名字，内容归谁。
    pub fn level_own(&self, level: usize) -> Own {
        self.rounds.get(level).map_or(self.own, |r| Own::V(r.outer))
    }

    fn is_outer(&self, own: Own) -> bool {
        matches!(own, Own::V(o) if self.rounds.iter().any(|r| r.outer == o))
    }

    /// 让 `v` 活得和 `owner` 一样久：列表和映射另做一份，字符串只在需要时复制（`host.owner_keep`）。
    pub fn keep_val(&mut self, owner: Value, v: Val, ty: &Ty) -> Val {
        if !self.cx.tys.has_heap(ty) {
            let Val::M(a) = v else { return v };
            let i = self.cx.tys.info(ty);
            let s = self.b.slot(i.size(), i.align());
            self.b.memcpy(s, a, i.size());
            return Val::M(s);
        }
        let i = self.cx.tys.info(ty);
        let src = self.to_mem(v, ty);
        let dst = self.b.slot(i.size(), i.align());
        let f = self.helper_copy(ty, true);
        self.b.call(&f, &[owner, dst, src], &[]);
        self.load_val(dst, ty)
    }

    // ------------------------------------------------------------ 重新算作刚开始

    /// 这个循环每一轮要不要 `host.fresh`：会等待，直接写在宿主调用的函数体、`during` 体里，不在 `trial`、`hold` 里，
    /// 也不在遍历 `many` 依赖的循环里（那里已经有外层的循环）。
    /// 函数是不是只由宿主调用，收尾时才知道（[`tidy`]）。
    pub fn can_fresh(&mut self, body: &Block) -> bool {
        let strand = self.cx.st.as_ref().map(|s| s.item);
        self.cx.v2
            && strand.is_some()
            && self.top == Some(self.scopes.len())
            && self.rounds.is_empty()
            && self.trials.is_empty()
            && self.open.is_empty()
            && !self.scopes.iter().flatten().any(|b| matches!(b.local, Local::Recv { .. }))
            && if self.stepping.is_some() {
                x_sema::waits::block_waits(self.cx.typed, self.cx.file, strand, body)
            } else {
                // 同步工具反复换树时，不能等整个激活结束才回收所有旧节点。
                let changes = self.changed_by_block(body);
                let st = self.cx.st.as_ref().unwrap();
                st.fields.iter().any(|(n, (_, t))| changes.names.contains(n) && self.cx.tys.has_box(t))
            }
    }

    /// 看得见的名字各留一份自己的，不再指着线的内存。
    pub fn own_names(&mut self) {
        let owner = self.owner();
        for s in 0..self.scopes.len() {
            for i in 0..self.scopes[s].len() {
                let b = self.scopes[s][i].clone();
                let heap = self.cx.tys.has_heap(&b.ty);
                match b.local {
                    Local::Val(v @ (Val::S(_) | Val::M(_))) if heap || matches!(v, Val::M(_)) => {
                        self.scopes[s][i].local = Local::Val(self.keep_val(owner, v, &b.ty));
                    }
                    Local::Var(a) if heap => {
                        let v = self.load_val(a, &b.ty);
                        let v = self.keep_val(owner, v, &b.ty);
                        self.store_val(a, v, &b.ty);
                    }
                    _ => {}
                }
            }
        }
    }

    // ------------------------------------------------------------ 放进位置、放掉旧值

    /// 要放进 `own` 名下的位置的值。
    pub fn placed(&mut self, own: Own, v: V, ty: &Ty) -> Val {
        if own == self.own || !self.cx.tys.has_heap(ty) {
            return self.owned(v, ty);
        }
        let o = self.own_value(own);
        if self.is_outer(own) {
            self.keep_val(o, v.v, ty)
        } else {
            self.clone_val_to(o, v.v, ty)
        }
    }

    /// `own` 名下的位置在线的内存里时才执行 `f`。`var` 接收者的位置是调用方给的，运行时才知道。
    fn if_strand(&mut self, own: Own, f: impl FnOnce(&mut Self, Value)) {
        if !self.cx.v2 || own == self.own || self.is_outer(own) {
            return;
        }
        match own {
            Own::Call => {}
            Own::Strand => {
                let o = self.own_value(own);
                f(self, o);
            }
            Own::V(o) => {
                let s = self.b.host1(Host::OwnerStrand);
                let c = self.b.icmp(IntCC::Eq, o, s);
                let yes = self.b.blk("strand_owned");
                let end = self.b.blk("dropped");
                self.b.brif(c, yes, &[], end, &[]);
                self.b.switch_to(yes);
                f(self, o);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
            }
        }
    }

    /// 局部字符串和 Bytes 的内容可能仍由别的名字使用。
    pub fn drop_needed(&mut self, ty: &Ty, local: bool) -> bool {
        if local { self.cx.tys.has_mut_heap(ty) } else { self.cx.tys.has_heap(ty) }
    }

    pub fn flag(&mut self, initial: bool) -> Local {
        let slot = self.storage(&Ty::Bool);
        self.set_flag(&slot, initial);
        slot
    }

    pub fn set_flag(&mut self, slot: &Local, value: bool) {
        let a = self.local_addr(slot).unwrap();
        let bit = self.b.i8(i128::from(value));
        self.b.store(bit, a, 0);
    }

    fn free_local(&mut self, root: &Bind, at: Value, ty: &Ty) {
        if !self.trials.is_empty() || matches!(self.try_, TryMode::Report | TryMode::Branch { .. })
            || self.borrowed(&root.name) || !self.cx.tys.has_mut_heap(ty) {
            return;
        }
        self.free_mine(root, at, ty);
    }

    pub fn free_mine(&mut self, root: &Bind, at: Value, ty: &Ty) {
        let Some(mine) = &root.mine else { return };
        let a = self.local_addr(mine).unwrap();
        let owned = self.b.load(MType::I8, a, 0);
        self.when(owned, |me| {
            let owner = me.own_value(me.level_own(root.level));
            let f = me.helper_release(ty, true);
            me.b.call(&f, &[owner, at], &[]);
        });
    }

    /// 整体替换先写回，再处理旧槽。转交分支继承旧标志，不触碰交出去的值。
    pub fn replace_local(&mut self, root: &Bind, addr: Value, val: Val, passed: Option<Local>) {
        let ty = &root.ty;
        let Some(mine) = &root.mine else {
            self.store_val(addr, val, ty);
            return;
        };
        let info = self.cx.tys.info(ty);
        let old = self.b.slot(info.size(), info.align());
        self.b.memcpy(old, addr, info.size());
        self.store_val(addr, val, ty);
        let replace = |me: &mut Self| {
            me.free_local(root, old, ty);
            me.set_flag(mine, true);
        };
        if let Some(flag) = passed {
            let addr = self.local_addr(&flag).unwrap();
            let moved = self.b.load(MType::I8, addr, 0);
            let zero = self.b.i8(0);
            let unused = self.b.icmp(IntCC::Eq, moved, zero);
            self.when(unused, replace);
        } else {
            replace(self);
        }
    }

    /// 替换容器中的一项时，新值已经另造好，旧项还在原位。
    pub fn free_item(&mut self, base: &Expr, addr: Value, ty: &Ty) {
        if self.cx.tys.has_mut_heap(ty) {
            if let Some(root) = self.outer_local(base) {
                self.free_local(&root, addr, ty);
            }
        }
    }

    /// 位置在线的内存里时，放掉 `addr` 处的值占的内存。值本身不动，接着就要被盖掉或者去掉。
    pub fn drop_at(&mut self, own: Own, addr: Value, ty: &Ty) {
        if self.cx.tys.has_heap(ty) {
            self.if_strand(own, |me, o| {
                let f = me.helper_release(ty, false);
                me.b.call(&f, &[o, addr], &[]);
            });
        }
    }

    /// 清空 `p` 处的列表或映射以前，放掉里面的每一项。逐项放的循环要在辅助函数里：写在用户的函数里会在半路被停下来
    /// （codegen 的 `loops`），留下已经放掉、却还在列表里的内容。
    pub fn drop_items(&mut self, p: PlaceV, item: &Ty) {
        if !self.cx.tys.has_heap(item) {
            return;
        }
        self.if_strand(p.own, |me, o| {
            let hdr = me.b.load(MType::Ptr, p.addr, 0);
            let f = me.helper("x.drop_items", item, vec![MType::Ptr, MType::Ptr], |fl, ps, ty| {
                fl.drop_each(ps[0], ps[1], ty, false);
                fl.b.ret(&[]);
            });
            me.b.call(&f, &[o, hdr], &[]);
        });
    }

    /// 往 `p` 处的列表或映射里加东西：换了更大的数据块时放掉原来的。
    pub fn growing<T>(&mut self, p: PlaceV, f: impl FnOnce(&mut Self) -> T) -> T {
        let watch = self.cx.v2 && p.own != self.own && !self.is_outer(p.own);
        let old = watch.then(|| self.call_rt("x.rt.data_of", &[p.addr], &[MType::Ptr])[0]);
        let r = f(self);
        if let Some(old) = old {
            let o = self.own_value(p.own);
            self.call_rt("x.rt.grown", &[o, p.addr, old], &[]);
        }
        r
    }

    /// 登记逆操作、静止时的动作以前，给它的环境准备主人：执行完或者作废以后一起放掉。
    pub fn undo_owner(&mut self) -> Value {
        self.b.host1(if self.cx.v2 { Host::OwnerUndo } else { Host::OwnerStrand })
    }

    /// `x.drop.T(owner, at)`：放掉 `at` 处的值在 `owner` 名下的每一块。
    pub fn helper_release(&mut self, ty: &Ty, local: bool) -> String {
        let name = if local { "x.free" } else { "x.drop" };
        self.helper(name, ty, vec![MType::Ptr, MType::Ptr], move |fl, ps, ty| {
            fl.drop_body(ps[0], ps[1], ty, local);
            fl.b.ret(&[]);
        })
    }
}

/// 函数会不会在调用方当前的临时主人名下分配：直接的，或者经由它调用的函数。
fn allocates(op: &Op, callees: &HashSet<String>) -> bool {
    match op {
        // 取当前的主人就是为了用它分配，或者交给别的函数分配。原生函数的主人由参数给出。
        Op::Host(h) => !matches!(
            h,
            Host::State
                | Host::OwnerStrand
                | Host::OwnerEnter
                | Host::OwnerNext { .. }
                | Host::OwnerLeave { .. }
                | Host::OwnerUndo
                | Host::Fresh
                | Host::Alloc { .. }
                | Host::Free { .. }
                | Host::Log { .. }
                | Host::Report { .. }
                | Host::FieldWrite { .. }
                | Host::Undo { .. }
                | Host::AfterQuiet { .. }
                | Host::Trial
                | Host::TrialOk { .. }
                | Host::Hold
                | Host::HoldEnd
                | Host::Many { .. }
                | Host::ManyNext
                | Host::ManyEnd
                | Host::Now
                | Host::Mono
                | Host::Sleep { .. }
        ),
        Op::Call { func, .. } => callees.contains(func),
        _ => false,
    }
}

/// 去掉用不着的：
/// - 一轮里什么也不分配的循环，不用自己的主人，免得纯计算的循环每一轮都去问宿主；
/// - 被本线别的函数直接调用的函数，调用方手里可能有指向线的内存的值，不能 `host.fresh`。
pub fn tidy(unit: &mut Unit, loops: &[Loop], entries: &HashSet<String>) {
    let mut called = HashSet::new();
    for f in &unit.funcs {
        if !entries.contains(&f.name) {
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                if let Op::Call { func, .. } = &i.op {
                    called.insert(func.clone());
                }
            }
        }
    }
    let at: HashMap<String, usize> = unit.funcs.iter().enumerate().map(|(i, f)| (f.name.clone(), i)).collect();
    for f in &mut unit.funcs {
        if called.contains(&f.name) {
            for b in &mut f.blocks {
                b.insts.retain(|i| !matches!(i.op, Op::Host(Host::Fresh)));
            }
        }
    }
    // 外面的主人只在有东西要带出去时才用得着。
    for l in loops {
        if let Some(&i) = at.get(&l.func) {
            forget(&mut unit.funcs[i], l.outer);
        }
    }
    let mut busy: HashSet<String> = HashSet::new();
    loop {
        let more: Vec<String> = unit
            .funcs
            .iter()
            .filter(|f| !busy.contains(&f.name) && f.blocks.iter().flat_map(|b| &b.insts).any(|i| allocates(&i.op, &busy)))
            .map(|f| f.name.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        busy.extend(more);
    }
    for l in loops {
        let Some(&i) = at.get(&l.func) else { continue };
        let f = &mut unit.funcs[i];
        let idle = !f.blocks.iter().filter(|b| l.blocks.contains(&b.name)).flat_map(|b| &b.insts).any(|i| allocates(&i.op, &busy) || matches!(i.op, Op::Host(Host::Fresh)));
        // 状态机里跨过等待的值换了名字，认不全就留着。
        let mine = |op: &Op| matches!(op, Op::Host(Host::OwnerNext { owner } | Host::OwnerLeave { owner }) if *owner == l.id);
        let marks = f.blocks.iter().flat_map(|b| &b.insts).filter(|i| mine(&i.op)).count();
        if idle && marks == uses(f, l.id) {
            for b in &mut f.blocks {
                b.insts.retain(|i| !mine(&i.op) && i.results != [l.id]);
            }
        }
    }
}

fn uses(f: &Func, v: Value) -> usize {
    let mut n = 0;
    for b in &f.blocks {
        for i in &b.insts {
            n += i.op.clone().operands_mut().into_iter().filter(|x| **x == v).count();
        }
        n += b.term.clone().operands_mut().into_iter().filter(|x| **x == v).count();
    }
    n
}

/// 没有人用的主人不去取。
fn forget(f: &mut Func, v: Value) {
    if uses(f, v) == 0 {
        for b in &mut f.blocks {
            b.insts.retain(|i| i.results != [v] || !matches!(i.op, Op::Host(Host::OwnerCall)));
        }
    }
}
