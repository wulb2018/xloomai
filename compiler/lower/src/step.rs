//! v0.2 的状态机（spec/xir.md 8.3、第 13 节）。
//!
//! 降级先把 `step` 函数当成普通的函数生成，只在等待的地方写成"执行等待指令；还没好就记下恢复点、返回
//! PENDING"，恢复点由入口块的 `switch` 直接跳到那条等待指令。这样生成的函数在恢复点之后还会用到上一次执行里
//! 算出的值，最后由 [`FB::stepify`] 把它们安排好：
//!
//! - `slot` 都换成帧里的一块（函数返回 PENDING 以后 `slot` 就失效了），执行到这条指令时照样清零；
//! - 从某个恢复点出发、不经过定义就能走到的使用：值算出来时存进帧，用到它的块开头从帧里读出来；
//!   常量和"帧的地址加常量"不存，在用到的块里重新算。

use std::collections::{HashMap, HashSet};

use x_xir::{BinaryOp, Frame, Host, Inst, IntCC, MType, Op, Pos, Value};

use crate::body::Fl;
use crate::build::{Bid, FB};
use crate::expr::Abi;
use crate::layout::up;

/// 正在降级的状态机：帧的地址（入口块的参数）和恢复点（编号从 1 开始）。
pub struct Stepping {
    pub frame: Value,
    pub resumes: Vec<Bid>,
}

/// `step local` 函数的帧开头（xir.md 13.1 说"参数、结果的位置由降级安排"）：
/// 偏移 0 是恢复点，从 8 开始依次放参数（和 `local` 函数的参数一样，内存里的值放地址），然后是结果。
/// 返回参数的偏移、结果的偏移和开头的大小。
pub fn local_layout(params: &[MType], rets: &[MType]) -> (Vec<u64>, Vec<u64>, u64) {
    let mut end = 8;
    let mut place = |t: &MType| {
        let n = u64::from(t.bytes());
        let off = up(end, n);
        end = off + n;
        off
    };
    let ps = params.iter().map(&mut place).collect();
    let rs = rets.iter().map(&mut place).collect();
    (ps, rs, end)
}

/// 帧里的空间，从固定的开头之后依次分配。
struct Lay {
    size: u64,
    align: u64,
}

impl Lay {
    fn take(&mut self, size: u64, align: u64) -> u64 {
        let align = align.max(1);
        let off = up(self.size, align);
        self.size = off + size;
        self.align = self.align.max(align);
        off
    }
}

/// 值在哪里定义：块和块里的位置（块参数是 `None`）。
#[derive(Clone, Copy)]
struct Def {
    block: usize,
    at: Option<usize>,
}

impl FB {
    /// 把生成好的状态机安排妥当（见模块的说明）。入口块（块 0）的 `switch` 要已经写好；入口块每次执行都会
    /// 重新执行，它算出的值随时可用。`header` 是帧开头固定的部分（xir.md 13.1 的表）。返回帧的大小和对齐。
    pub fn stepify(&mut self, fp: Value, header: u64, min_align: u64, resumes: &[Bid]) -> Frame {
        let mut lay = Lay { size: header, align: min_align };
        self.slots_to_frame(fp, &mut lay);

        let n = self.blocks.len();
        let index: HashMap<String, usize> = self.blocks.iter().enumerate().map(|(i, b)| (b.name.clone(), i)).collect();
        let succ: Vec<Vec<usize>> = self.blocks.iter().map(|b| b.term.targets().iter().filter_map(|t| index.get(&t.block).copied()).collect()).collect();

        // 每个值在哪里定义；单个结果的指令记下指令本身（重新计算用）。
        let mut defs: HashMap<Value, Def> = HashMap::new();
        let mut ops: HashMap<Value, Op> = HashMap::new();
        for (bi, b) in self.blocks.iter().enumerate() {
            for (v, _) in &b.params {
                defs.insert(*v, Def { block: bi, at: None });
            }
            for (ii, inst) in b.insts.iter().enumerate() {
                for r in &inst.results {
                    defs.insert(*r, Def { block: bi, at: Some(ii) });
                }
                if inst.results.len() == 1 {
                    ops.insert(inst.results[0], inst.op.clone());
                }
            }
        }

        // 每个块用到的、在别的块里定义的值。
        let mut used: Vec<Vec<Value>> = vec![Vec::new(); n];
        for (bi, b) in self.blocks.iter_mut().enumerate() {
            let mut seen = HashSet::new();
            let mut note = |v: Value| {
                if let Some(d) = defs.get(&v) {
                    if d.block != bi && d.block != 0 && seen.insert(v) {
                        used[bi].push(v);
                    }
                }
            };
            for inst in b.insts.iter_mut() {
                for v in inst.op.operands_mut() {
                    note(*v);
                }
            }
            for v in b.term.operands_mut() {
                note(*v);
            }
        }

        // 定义所在的块 → 这些值在哪些块里用到。
        let mut by_def: Vec<Vec<(usize, Value)>> = vec![Vec::new(); n];
        for (u, vs) in used.iter().enumerate() {
            for &v in vs {
                by_def[defs[&v].block].push((u, v));
            }
        }
        // 值 → 要在开头读出它的块：从别的恢复点出发、不经过定义它的块 d 就能走到的。
        let mut need: HashMap<Value, Vec<usize>> = HashMap::new();
        // 块最近一次是在看哪个 d 的时候走到的。
        let mut seen: Vec<usize> = vec![usize::MAX; n];
        for (d, uses) in by_def.iter().enumerate().filter(|(_, uses)| !uses.is_empty()) {
            let mut stack: Vec<usize> = resumes.iter().map(|b| b.0).filter(|&r| r != d).collect();
            for &r in &stack {
                seen[r] = d;
            }
            while let Some(x) = stack.pop() {
                for &s in &succ[x] {
                    if s != d && seen[s] != d {
                        seen[s] = d;
                        stack.push(s);
                    }
                }
            }
            for &(u, v) in uses.iter().filter(|(u, _)| seen[*u] == d) {
                need.entry(v).or_default().push(u);
            }
        }
        if need.is_empty() {
            return Frame { size: up(lay.size, lay.align), align: lay.align };
        }

        // 能重新算的值：常量，以及操作数都随时可用或能重新算的 `padd`。
        fn remat(v: Value, defs: &HashMap<Value, Def>, ops: &HashMap<Value, Op>) -> bool {
            if defs.get(&v).is_none_or(|d| d.block == 0) {
                return true;
            }
            match ops.get(&v) {
                Some(Op::Iconst { .. } | Op::Fconst { .. } | Op::Null | Op::Data(_) | Op::Func(_)) => true,
                Some(Op::Binary { op: BinaryOp::Padd, a, b }) => remat(*a, defs, ops) && remat(*b, defs, ops),
                _ => false,
            }
        }
        let mut spill: HashMap<Value, (u64, MType)> = HashMap::new();
        let mut keys: Vec<Value> = need.keys().copied().collect();
        keys.sort();
        for v in keys {
            if !remat(v, &defs, &ops) {
                let t = self.ty(v).unwrap_or(MType::I64);
                let size = u64::from(t.bytes());
                spill.insert(v, (lay.take(size, size), t));
            }
        }

        // 算出时存进帧。
        let mut stores: Vec<Vec<(Option<usize>, Value)>> = vec![Vec::new(); n];
        for (v, _) in spill.iter() {
            let d = defs[v];
            stores[d.block].push((d.at, *v));
        }
        for (bi, list) in stores.into_iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            let insts = std::mem::take(&mut self.blocks[bi].insts);
            let mut out = Vec::with_capacity(insts.len() + list.len());
            let store = |v: Value, spill: &HashMap<Value, (u64, MType)>| Inst {
                results: vec![],
                op: Op::Store { value: v, ptr: fp, offset: spill[&v].0 as i64 },
                pos: Pos::default(),
            };
            for (at, v) in &list {
                if at.is_none() {
                    out.push(store(*v, &spill));
                }
            }
            for (ii, inst) in insts.into_iter().enumerate() {
                out.push(inst);
                for (at, v) in &list {
                    if *at == Some(ii) {
                        out.push(store(*v, &spill));
                    }
                }
            }
            self.blocks[bi].insts = out;
        }

        // 用到的块开头读出来（或者重新算），块里的使用都换成新的值。
        let mut per_block: Vec<Vec<Value>> = vec![Vec::new(); n];
        for (v, us) in &need {
            for &u in us {
                per_block[u].push(*v);
            }
        }
        for (u, mut vs) in per_block.into_iter().enumerate() {
            if vs.is_empty() {
                continue;
            }
            vs.sort();
            let mut map: HashMap<Value, Value> = HashMap::new();
            let mut pre = Vec::new();
            for v in vs {
                let nv = match spill.get(&v) {
                    Some(&(off, t)) => {
                        let nv = self.fresh(Some(t));
                        pre.push(Inst { results: vec![nv], op: Op::Load { ty: t, ptr: fp, offset: off as i64 }, pos: Pos::default() });
                        nv
                    }
                    None => self.rebuild(v, &defs, &ops, &mut map, &mut pre),
                };
                map.insert(v, nv);
            }
            let b = &mut self.blocks[u];
            for inst in b.insts.iter_mut() {
                for x in inst.op.operands_mut() {
                    if let Some(y) = map.get(x) {
                        *x = *y;
                    }
                }
            }
            for x in b.term.operands_mut() {
                if let Some(y) = map.get(x) {
                    *x = *y;
                }
            }
            pre.append(&mut b.insts);
            b.insts = pre;
        }
        Frame { size: up(lay.size, lay.align), align: lay.align }
    }

    /// 在块的开头重新算一个值（常量、`padd`），返回新的值。
    fn rebuild(&mut self, v: Value, defs: &HashMap<Value, Def>, ops: &HashMap<Value, Op>, map: &mut HashMap<Value, Value>, pre: &mut Vec<Inst>) -> Value {
        if defs.get(&v).is_none_or(|d| d.block == 0) {
            return v;
        }
        if let Some(&x) = map.get(&v) {
            return x;
        }
        let mut op = ops[&v].clone();
        let operands: Vec<Value> = op.operands_mut().into_iter().map(|x| *x).collect();
        let fresh: Vec<Value> = operands.into_iter().map(|x| self.rebuild(x, defs, ops, map, pre)).collect();
        for (slot, x) in op.operands_mut().into_iter().zip(fresh) {
            *slot = x;
        }
        let nv = self.fresh(self.ty(v));
        pre.push(Inst { results: vec![nv], op, pos: Pos::default() });
        map.insert(v, nv);
        nv
    }

    /// `slot` 换成帧里的一块：`padd 帧, 偏移`，再清零（入口块里的不清零：入口块每次执行都会经过）。
    fn slots_to_frame(&mut self, fp: Value, lay: &mut Lay) {
        for bi in 0..self.blocks.len() {
            if !self.blocks[bi].insts.iter().any(|i| matches!(i.op, Op::Slot { .. })) {
                continue;
            }
            let insts = std::mem::take(&mut self.blocks[bi].insts);
            let mut out = Vec::with_capacity(insts.len() + 4);
            for inst in insts {
                let Op::Slot { size, align } = inst.op else {
                    out.push(inst);
                    continue;
                };
                let off = lay.take(size, align);
                let v = inst.results[0];
                let c = self.fresh(Some(MType::I64));
                out.push(Inst { results: vec![c], op: Op::Iconst { ty: MType::I64, value: i128::from(off) }, pos: inst.pos });
                out.push(Inst { results: vec![v], op: Op::Binary { op: BinaryOp::Padd, a: fp, b: c }, pos: inst.pos });
                if bi != 0 {
                    let z = self.fresh(Some(MType::I8));
                    let len = self.fresh(Some(MType::I64));
                    out.push(Inst { results: vec![z], op: Op::Iconst { ty: MType::I8, value: 0 }, pos: inst.pos });
                    out.push(Inst { results: vec![len], op: Op::Iconst { ty: MType::I64, value: i128::from(size) }, pos: inst.pos });
                    out.push(Inst { results: vec![], op: Op::Memset { dst: v, byte: z, len }, pos: inst.pos });
                }
            }
            self.blocks[bi].insts = out;
        }
    }
}

impl Fl<'_, '_, '_, '_> {
    fn frame_ptr(&self) -> Value {
        self.stepping.as_ref().expect("only in a state machine").frame
    }

    /// 登记一个恢复点，返回它的编号。
    fn resume_point(&mut self, b: Bid) -> usize {
        self.b.pin(b);
        let st = self.stepping.as_mut().expect("only in a state machine");
        st.resumes.push(b);
        st.resumes.len()
    }

    /// 停下：记下恢复点，返回 `code`（默认 2，PENDING）。
    fn suspend(&mut self, k: usize, code: Option<Value>) {
        let fp = self.frame_ptr();
        let kv = self.b.i32(k as i128);
        self.b.store(kv, fp, 0);
        let r = match code {
            Some(r) => r,
            None => self.b.i32(2),
        };
        self.b.ret(&[r]);
    }

    /// 状态机里的一条等待指令（xir.md 13.4）：正常执行到这里时先清零等待格（帧里的一块），再执行指令；
    /// 结果是 `not_yet`（还没好）时记下恢复点、返回 PENDING，醒来以后从这条指令重新执行。返回指令的结果。
    pub fn wait_host(&mut self, not_yet: i128, make: impl FnOnce(Value) -> Host) -> Value {
        let cell = self.b.slot(16, 8);
        let live = self.b.live();
        let again = self.b.blk("again");
        self.b.jump(again, &[]);
        self.b.switch_to(again);
        let r = self.b.host1(make(cell));
        if !live {
            return r;
        }
        let k = self.resume_point(again);
        let t = self.b.ty(r).unwrap_or(MType::I32);
        let nv = self.b.iconst(t, not_yet);
        let c = self.b.icmp(IntCC::Eq, r, nv);
        let pend = self.b.blk("pending");
        let go = self.b.blk("resumed");
        self.b.brif(c, pend, &[], go, &[]);
        self.b.switch_to(pend);
        self.suspend(k, None);
        self.b.switch_to(go);
        r
    }

    /// 在状态机里调用一个 `step local` 函数（xir.md 13.1）：在临时主人名下给它分配帧（大小在全部函数降级完以后
    /// 填上），把参数存进去，调用；它停下时这里也记下恢复点、把它的结果原样返回，醒来以后用同一个帧再调用一次。
    /// 做完以后从它的帧里取出结果，放弃这块帧。
    pub fn call_step(&mut self, callee: &str, args: &[Value], abi: &Abi) -> Vec<Value> {
        let (poffs, roffs, _) = local_layout(&abi.params, &abi.rets);
        let own = self.b.host1(Host::OwnerCall);
        let size = self.b.i64(0);
        self.cx.frame_fixups.push((self.b.name.clone(), size, callee.to_string()));
        let align = self.b.i64(16);
        let fr = self.b.host1(Host::Alloc { owner: own, size, align });
        for (v, off) in args.iter().zip(&poffs) {
            self.b.store(*v, fr, *off as i64);
        }
        let live = self.b.live();
        let again = self.b.blk("again");
        self.b.jump(again, &[]);
        self.b.switch_to(again);
        let r = self.b.call(callee, &[fr], &[MType::I32])[0];
        if live {
            let k = self.resume_point(again);
            let z = self.b.i32(0);
            let done = self.b.icmp(IntCC::Eq, r, z);
            let pend = self.b.blk("pending");
            let go = self.b.blk("returned");
            self.b.brif(done, go, &[], pend, &[]);
            self.b.switch_to(pend);
            self.suspend(k, Some(r));
            self.b.switch_to(go);
        }
        let rets: Vec<Value> = abi.rets.iter().zip(&roffs).map(|(t, off)| self.b.load(*t, fr, *off as i64)).collect();
        let own = self.b.host1(Host::OwnerCall);
        self.b.op0(Op::Host(Host::Free { owner: own, ptr: fr }));
        rets
    }

    /// 状态机结束：恢复点清零（织入体、`during` 体的帧下一次执行时还会用），返回 0（DONE）。
    pub fn step_done(&mut self) {
        let fp = self.frame_ptr();
        let z = self.b.i32(0);
        self.b.store(z, fp, 0);
        let z = self.b.i32(0);
        self.b.term_dead(x_xir::Term::Return(vec![z]));
    }

    /// 要调用的 X 函数。在 v0.2 的状态机里调用会等待的函数时要它的 `step local` 版本，第二个结果是 true；
    /// 别处（不是状态机的代码）调用的是普通版本，里面的等待是阻塞的。
    pub fn want_callee(&mut self, job: crate::cx::Job) -> (String, bool) {
        if self.stepping.is_some() && self.cx.may_wait(&job) {
            if let Some(s) = job.stepped() {
                return (self.cx.want(s), true);
            }
        }
        (self.cx.want(job), false)
    }

    /// `together` 的分支用 `?` 传出错误时的返回值：`branch` 函数是 1，`step branch` 是 3（xir.md 13.3）。
    pub fn branch_error(&mut self) -> Value {
        let code = if self.stepping.is_some() { 3 } else { 1 };
        self.b.i32(code)
    }

    /// 从里到外关掉第 `from` 个以后打开的 `hold`、`many` 循环（提前离开时也要配对，xir.md 7.9、13.7）。
    pub fn close(&mut self, from: usize) {
        for i in (from..self.open.len()).rev() {
            self.b.op0(Op::Host(match self.open[i] {
                crate::body::Open::Hold => Host::HoldEnd,
                crate::body::Open::Many => Host::ManyEnd,
            }));
        }
    }
}
