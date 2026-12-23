//! 逐条生成 XIR 函数的构造器。

use x_xir::{BinaryOp, Block, ConvertOp, Func, FuncKind, Host, Inst, IntCC, MType, Op, Pos, Target, Term, Value};

/// 块的编号（在 `FB::blocks` 里的位置）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Bid(pub usize);

pub struct FB {
    pub name: String,
    pub kind: FuncKind,
    pub params: Vec<MType>,
    pub rets: Vec<MType>,
    pub(crate) blocks: Vec<Block>,
    /// 每个块是否已经有终结指令。
    done: Vec<bool>,
    /// 走不到的块（`return` 等之后为了放后面的代码而建的）。
    dead: Vec<bool>,
    /// 从走得到的块跳过来的次数。
    preds: Vec<u32>,
    /// 没有跳转也走得到的块：入口、状态机的起点和恢复点（由入口块的分派跳过来）。
    pinned: Vec<bool>,
    cur: usize,
    /// 正在降级的代码来自哪个文件的哪一行（`Op::At`，xir.md 13.12）。不知道时是 `None`。
    pub at: Option<(u32, u32)>,
    /// 每个块里最后写出的位置。
    said: Vec<Option<(u32, u32)>>,
    next: u32,
    /// 值的类型（`slot`、`load` 等的结果）。
    pub(crate) types: Vec<Option<MType>>,
}

fn pos() -> Pos {
    Pos::default()
}

/// 执行时可能断线，或者会调用别的代码的指令。
fn can_fail(op: &Op) -> bool {
    use BinaryOp::*;
    match op {
        Op::Call { .. } | Op::CallPtr { .. } | Op::Convert { .. } | Op::Unary { .. } => true,
        Op::Host(h) => !matches!(h, Host::OwnerCall | Host::OwnerStrand | Host::OwnerEnter | Host::OwnerNext { .. } | Host::OwnerLeave { .. } | Host::OwnerUndo | Host::Fresh | Host::State),
        Op::Binary { op, .. } => matches!(op, IaddS | IaddU | IsubS | IsubU | ImulS | ImulU | Sdiv | Udiv | Srem | Urem),
        _ => false,
    }
}

impl FB {
    /// 新建函数；入口块的参数就是函数的参数，返回入口块的参数值。
    pub fn new(name: &str, kind: FuncKind, params: Vec<MType>, rets: Vec<MType>) -> (FB, Vec<Value>) {
        let mut fb = FB { name: name.to_string(), kind, params: params.clone(), rets, blocks: Vec::new(), done: Vec::new(), dead: Vec::new(), preds: Vec::new(), pinned: Vec::new(), cur: 0, at: None, said: Vec::new(), next: 0, types: Vec::new() };
        let (b, vs) = fb.block("b", &params);
        fb.cur = b.0;
        (fb, vs)
    }

    pub(crate) fn fresh(&mut self, t: Option<MType>) -> Value {
        let v = Value(self.next);
        self.next += 1;
        self.types.push(t);
        v
    }

    pub fn ty(&self, v: Value) -> Option<MType> {
        self.types.get(v.0 as usize).copied().flatten()
    }

    /// 新建一个块（不切换过去）。块名是 `hint` 加序号。
    pub fn block(&mut self, hint: &str, params: &[MType]) -> (Bid, Vec<Value>) {
        let id = self.blocks.len();
        let ps: Vec<(Value, MType)> = params.iter().map(|&t| (self.fresh(Some(t)), t)).collect();
        let vs = ps.iter().map(|(v, _)| *v).collect();
        self.blocks.push(Block { name: format!("{hint}{id}"), params: ps, insts: Vec::new(), term: Term::Cancel, pos: pos(), term_pos: pos() });
        self.done.push(false);
        self.dead.push(false);
        self.preds.push(0);
        self.pinned.push(id == 0);
        self.said.push(None);
        (Bid(id), vs)
    }

    /// 只要块，不要参数。
    pub fn blk(&mut self, hint: &str) -> Bid {
        self.block(hint, &[]).0
    }

    pub fn switch_to(&mut self, b: Bid) {
        self.cur = b.0;
    }

    pub fn cur(&self) -> Bid {
        Bid(self.cur)
    }

    /// 当前块已经结束（后面的代码走不到）。
    pub fn ended(&self) -> bool {
        self.done[self.cur]
    }

    /// 当前位置走得到：块没有结束，不是 `return` 之后的死块，并且有走得到的块跳过来（或者是固定的起点）。
    pub fn live(&self) -> bool {
        let c = self.cur;
        !self.done[c] && !self.dead[c] && (self.pinned[c] || self.preds[c] > 0)
    }

    /// 标记一个没有跳转也走得到的块。
    pub fn pin(&mut self, b: Bid) {
        self.pinned[b.0] = true;
    }

    pub fn entry(&self) -> Bid {
        Bid(0)
    }

    fn target(&self, b: Bid, args: &[Value]) -> Target {
        Target { block: self.blocks[b.0].name.clone(), args: args.to_vec() }
    }

    /// 结束当前块。当前块已经结束时（走不到的代码）什么也不做。
    pub fn term(&mut self, t: Term) {
        if self.done[self.cur] {
            return;
        }
        let live = self.live();
        self.done[self.cur] = true;
        if !live {
            // 走不到的块不跳到别处，免得给后面的块凭空添上前驱；结尾时成为 cancel。
            return;
        }
        if matches!(t, Term::Fail { .. }) {
            self.say();
        }
        for tg in t.targets() {
            if let Some(i) = self.blocks.iter().position(|b| b.name == tg.block) {
                self.preds[i] += 1;
            }
        }
        self.blocks[self.cur].term = t;
    }

    /// 结束当前块，并切到一个新的走不到的块，免得后面的代码写在已经结束的块里。
    pub fn term_dead(&mut self, t: Term) {
        self.term(t);
        let d = self.blk("dead");
        self.dead[d.0] = true;
        self.switch_to(d);
    }

    pub fn jump(&mut self, b: Bid, args: &[Value]) {
        let t = self.target(b, args);
        self.term(Term::Jump(t));
    }

    pub fn brif(&mut self, c: Value, a: Bid, aa: &[Value], b: Bid, ba: &[Value]) {
        let then = self.target(a, aa);
        let other = self.target(b, ba);
        self.term(Term::Brif { cond: c, then, other });
    }

    pub fn switch(&mut self, v: Value, default: Bid, cases: &[(i128, Bid)]) {
        let d = self.target(default, &[]);
        let cs = cases.iter().map(|&(n, b)| (n, self.target(b, &[]))).collect();
        self.term(Term::Switch { value: v, default: d, cases: cs });
    }

    /// 改写入口块的终结指令（状态机的分派在最后才知道全部恢复点）。
    pub fn set_entry_switch(&mut self, b: Bid, v: Value, default: Bid, cases: &[(i128, Bid)]) {
        let d = self.target(default, &[]);
        let cs = cases.iter().map(|&(n, x)| (n, self.target(x, &[]))).collect();
        self.blocks[b.0].term = Term::Switch { value: v, default: d, cases: cs };
        self.done[b.0] = true;
    }

    pub fn ret(&mut self, vs: &[Value]) {
        self.term(Term::Return(vs.to_vec()));
    }

    // ------------------------------------------------------------ 指令

    /// 可能断线的指令、调用之前写出源码位置，和这一块里上一次写的一样时不重复。
    fn say(&mut self) {
        let Some((file, line)) = self.at else { return };
        if self.said[self.cur] != self.at {
            self.said[self.cur] = self.at;
            self.blocks[self.cur].insts.push(Inst { results: Vec::new(), op: Op::At { file, line }, pos: pos() });
        }
    }

    fn push(&mut self, results: Vec<Value>, op: Op) {
        if self.done[self.cur] {
            // 走不到的代码：放进一个新的死块，保持每个块只有一条终结指令。
            let d = self.blk("dead");
            self.dead[d.0] = true;
            self.cur = d.0;
        }
        if can_fail(&op) {
            self.say();
        }
        self.blocks[self.cur].insts.push(Inst { results, op, pos: pos() });
    }

    pub fn op0(&mut self, op: Op) {
        self.push(Vec::new(), op);
    }

    pub fn op1(&mut self, op: Op, t: MType) -> Value {
        let v = self.fresh(Some(t));
        self.push(vec![v], op);
        v
    }

    pub fn opn(&mut self, op: Op, ts: &[MType]) -> Vec<Value> {
        let vs: Vec<Value> = ts.iter().map(|&t| self.fresh(Some(t))).collect();
        self.push(vs.clone(), op);
        vs
    }

    pub fn iconst(&mut self, t: MType, v: i128) -> Value {
        self.op1(Op::Iconst { ty: t, value: v }, t)
    }

    pub fn i64(&mut self, v: i128) -> Value {
        self.iconst(MType::I64, v)
    }

    pub fn i32(&mut self, v: i128) -> Value {
        self.iconst(MType::I32, v)
    }

    pub fn i8(&mut self, v: i128) -> Value {
        self.iconst(MType::I8, v)
    }

    pub fn fconst(&mut self, t: MType, v: f64) -> Value {
        self.op1(Op::Fconst { ty: t, value: v }, t)
    }

    pub fn null(&mut self) -> Value {
        self.op1(Op::Null, MType::Ptr)
    }

    pub fn data(&mut self, name: &str) -> Value {
        self.op1(Op::Data(name.to_string()), MType::Ptr)
    }

    pub fn func_addr(&mut self, name: &str) -> Value {
        self.op1(Op::Func(name.to_string()), MType::Ptr)
    }

    pub fn slot(&mut self, size: u64, align: u64) -> Value {
        self.op1(Op::Slot { size: size.max(1), align: align.max(1) }, MType::Ptr)
    }

    pub fn bin(&mut self, op: BinaryOp, a: Value, b: Value) -> Value {
        let t = match op {
            BinaryOp::Padd => MType::Ptr,
            BinaryOp::Pdiff => MType::I64,
            _ => self.ty(a).unwrap_or(MType::I64),
        };
        self.op1(Op::Binary { op, a, b }, t)
    }

    pub fn icmp(&mut self, cond: IntCC, a: Value, b: Value) -> Value {
        self.op1(Op::Icmp { cond, a, b }, MType::I8)
    }

    pub fn conv(&mut self, op: ConvertOp, to: MType, a: Value) -> Value {
        self.op1(Op::Convert { op, to, a }, to)
    }

    pub fn load(&mut self, t: MType, p: Value, off: i64) -> Value {
        self.op1(Op::Load { ty: t, ptr: p, offset: off }, t)
    }

    pub fn store(&mut self, v: Value, p: Value, off: i64) {
        self.op0(Op::Store { value: v, ptr: p, offset: off });
    }

    pub fn padd(&mut self, p: Value, off: i64) -> Value {
        if off == 0 {
            return p;
        }
        let n = self.i64(i128::from(off));
        self.bin(BinaryOp::Padd, p, n)
    }

    /// `cond` 是 1 时是 `a`，否则是 `b`。
    pub fn select(&mut self, cond: Value, a: Value, b: Value) -> Value {
        let t = self.ty(a).unwrap_or(MType::I64);
        self.op1(Op::Select { cond, a, b }, t)
    }

    pub fn paddv(&mut self, p: Value, n: Value) -> Value {
        self.bin(BinaryOp::Padd, p, n)
    }

    pub fn memcpy(&mut self, dst: Value, src: Value, n: u64) {
        if n == 0 {
            return;
        }
        let len = self.i64(i128::from(n));
        self.op0(Op::Memcpy { dst, src, len });
    }

    pub fn memcpyv(&mut self, dst: Value, src: Value, len: Value) {
        self.op0(Op::Memcpy { dst, src, len });
    }

    pub fn memset0(&mut self, dst: Value, n: u64) {
        if n == 0 {
            return;
        }
        let b = self.i8(0);
        let len = self.i64(i128::from(n));
        self.op0(Op::Memset { dst, byte: b, len });
    }

    pub fn call(&mut self, f: &str, args: &[Value], rets: &[MType]) -> Vec<Value> {
        self.opn(Op::Call { func: f.to_string(), args: args.to_vec() }, rets)
    }

    pub fn host(&mut self, h: Host) -> Vec<Value> {
        let ts = h.results().to_vec();
        self.opn(Op::Host(h), &ts)
    }

    pub fn host1(&mut self, h: Host) -> Value {
        self.host(h)[0]
    }

    /// `host.alloc o, size, align`。
    pub fn alloc(&mut self, owner: Value, size: u64, align: u64) -> Value {
        let s = self.i64(i128::from(size.max(1)));
        let a = self.i64(i128::from(align.max(1)));
        self.host1(Host::Alloc { owner, size: s, align: a })
    }

    pub fn allocv(&mut self, owner: Value, size: Value, align: u64) -> Value {
        let a = self.i64(i128::from(align.max(1)));
        self.host1(Host::Alloc { owner, size, align: a })
    }

    /// 取消点之后：结果不是 0 就以 `cancel` 结束。
    pub fn cancel_unless_zero(&mut self, r: Value) {
        let t = self.ty(r).unwrap_or(MType::I32);
        let z = self.iconst(t, 0);
        let bad = self.icmp(IntCC::Ne, r, z);
        let c = self.blk("cancelled");
        let ok = self.blk("ok");
        self.brif(bad, c, &[], ok, &[]);
        self.switch_to(c);
        self.term(Term::Cancel);
        self.switch_to(ok);
    }

    pub fn finish(mut self) -> Func {
        for (i, b) in self.blocks.iter_mut().enumerate() {
            if !self.done[i] {
                // 没有终结的块只可能是走不到的死块。
                b.term = Term::Cancel;
            }
        }
        // 去掉没有指令、没有前驱、不是入口的死块，让输出好读一些。
        let mut used = vec![false; self.blocks.len()];
        used[0] = true;
        for b in &self.blocks {
            for t in b.term.targets() {
                if let Some(i) = self.blocks.iter().position(|x| x.name == t.block) {
                    used[i] = true;
                }
            }
        }
        let blocks: Vec<Block> = self
            .blocks
            .into_iter()
            .enumerate()
            .filter(|(i, b)| used[*i] || !b.insts.is_empty() || !matches!(b.term, Term::Cancel))
            .map(|(_, b)| b)
            .collect();
        Func { name: self.name, params: self.params, rets: self.rets, kind: self.kind, blocks, pos: pos() }
    }
}
