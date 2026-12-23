//! 哪些栈槽可以放进寄存器，剩下的哪些字节要清零。
//!
//! 降级给每个 `var`、每条记录、大多数中间结果都开一个 `slot`。只被整格读写、或者整段复制的，地址没有交给别人，
//! 可以拆成一格一格的变量，由 Cranelift 分给寄存器。其余的仍在栈上，但接着就要写满的部分不用先清零。
use super::*;
use x::{Op, Value};

/// 太大的、格数太多的不拆，寄存器也放不下。
const SIZE: u64 = 256;
const CELLS: usize = 16;

/// 一格：在栈槽里的位置和类型。
type Cell = (i64, ir::Type);

/// 一个函数里的栈槽。
#[derive(Default)]
pub(super) struct Slots {
    /// 指向某个栈槽里固定位置的指针。
    at: HashMap<Value, (Value, i64)>,
    /// 写死的整数。
    consts: HashMap<Value, i128>,
    /// 放进寄存器的栈槽，格按位置排好。
    cells: HashMap<Value, Vec<Cell>>,
    /// 留在栈上的栈槽要清零的各段。
    zero: HashMap<Value, Vec<(i64, i64)>>,
}

impl Slots {
    /// `ptr` 指着放进寄存器的栈槽时，是哪一个、哪个位置。
    pub(super) fn place(&self, ptr: Value) -> Option<(Value, i64)> {
        self.at
            .get(&ptr)
            .copied()
            .filter(|(s, _)| self.cells.contains_key(s))
    }
    pub(super) fn cells(&self, slot: Value) -> Option<&[Cell]> {
        self.cells.get(&slot).map(Vec::as_slice)
    }
    pub(super) fn zero(&self, slot: Value) -> &[(i64, i64)] {
        self.zero.get(&slot).map_or(&[], Vec::as_slice)
    }
    /// 写死的长度。
    pub(super) fn len(&self, v: Value) -> Option<i64> {
        i64::try_from(*self.consts.get(&v)?).ok()
    }
}

/// 从入口走得到的块，支配块在前。
pub(super) fn order(f: &x::Func) -> Vec<&x::Block> {
    let by_name: HashMap<_, _> = f.blocks.iter().map(|b| (b.name.as_str(), b)).collect();
    let mut seen = HashSet::new();
    let mut stack: Vec<_> = f.blocks.first().into_iter().collect();
    let mut out = Vec::new();
    while let Some(block) = stack.pop() {
        if seen.insert(block.name.as_str()) {
            out.push(block);
            let next = block.term.targets();
            stack.extend(next.into_iter().rev().map(|t| by_name[t.block.as_str()]));
        }
    }
    out
}

/// 整段的读写。`src` 是空的时候是清零。
struct Move {
    dst: Value,
    src: Option<Value>,
    len: i64,
}

/// 还在考察的栈槽。
struct Slot {
    size: i64,
    cells: Vec<Cell>,
}

#[derive(Default)]
struct Scan {
    slots: HashMap<Value, Slot>,
    at: HashMap<Value, (Value, i64)>,
    moves: Vec<Move>,
}

impl Scan {
    /// `v` 指着的栈槽不能放进寄存器。
    fn drop(&mut self, v: Value) {
        if let Some((s, _)) = self.at.get(&v) {
            self.slots.remove(s);
        }
    }
    fn place(&self, v: Value) -> Option<(Value, i64)> {
        self.at
            .get(&v)
            .copied()
            .filter(|(s, _)| self.slots.contains_key(s))
    }
    /// `slot` 的 `at` 处当作一格 `t` 来读写。返回有没有变化。
    fn touch(&mut self, slot: Value, at: i64, t: ir::Type) -> bool {
        let Some(s) = self.slots.get_mut(&slot) else {
            return false;
        };
        let end = at + i64::from(t.bytes());
        if s.cells.contains(&(at, t)) {
            return false;
        }
        let mixed = |(from, u): &Cell| *from < end && at < from + i64::from(u.bytes());
        if at < 0 || end > s.size || s.cells.len() == CELLS || s.cells.iter().any(mixed) {
            self.slots.remove(&slot);
        } else {
            s.cells.push((at, t));
        }
        true
    }
    /// 一段里的各格，位置从这一段的开头算。有一格只落进去一半时是 `None`。
    fn within(&self, (slot, at): (Value, i64), len: i64) -> Option<Vec<Cell>> {
        let s = &self.slots[&slot];
        let mut out = Vec::new();
        for (from, t) in &s.cells {
            let (from, to) = (from - at, from - at + i64::from(t.bytes()));
            match (from >= 0 && to <= len, to <= 0 || from >= len) {
                (true, _) => out.push((from, *t)),
                (_, true) => {}
                _ => return None,
            }
        }
        out.sort_by_key(|c| c.0);
        (at >= 0 && at + len <= s.size).then_some(out)
    }
    /// 复制的两边要按同样的格来分。`fill`：复制到外面的，没有人单独读写过的字节也要有格。返回有没有变化。
    fn flow(&mut self, i: usize, fill: bool) -> bool {
        let Move { dst, src, len } = self.moves[i];
        let (d, s) = (self.place(dst), src.and_then(|v| self.place(v)));
        let mut cells = [None, None];
        for (p, cells) in [d, s].into_iter().zip(&mut cells) {
            let Some(p) = p else { continue };
            *cells = self.within(p, len);
            if cells.is_none() {
                self.slots.remove(&p.0);
                return true;
            }
        }
        match (d, s, cells) {
            (Some(d), Some(s), _) if d.0 == s.0 => self.slots.remove(&d.0).is_some(),
            (Some(d), Some(s), [Some(a), Some(b)]) => {
                let mut changed = false;
                for (at, t) in a {
                    changed |= self.touch(s.0, s.1 + at, t);
                }
                for (at, t) in b {
                    changed |= self.touch(d.0, d.1 + at, t);
                }
                changed
            }
            (None, Some((s, at)), [_, Some(have)]) if fill => {
                let (mut changed, mut from) = (false, 0);
                let end = have.iter().map(|(a, t)| (*a, a + i64::from(t.bytes())));
                for (a, next) in end.chain([(len, len)]) {
                    for (gap, t) in mem::pieces(from, a) {
                        changed |= self.touch(s, at + gap, t);
                    }
                    from = next;
                }
                changed
            }
            _ => false,
        }
    }
}

pub(super) fn slots(unit: &x::Unit, blocks: &[&x::Block]) -> Slots {
    let mut scan = Scan::default();
    let mut consts = HashMap::new();
    let mut types = HashMap::new();
    for b in blocks {
        types.extend(b.params.iter().copied());
        for i in &b.insts {
            let out = results(unit, &types, &i.op);
            types.extend(i.results.iter().copied().zip(out));
            let len = |v: &Value| consts.get(v).and_then(|n: &i128| i64::try_from(*n).ok());
            match &i.op {
                Op::Iconst { value, .. } => {
                    consts.insert(i.results[0], *value);
                }
                Op::Slot { size, .. } => {
                    let size = *size;
                    scan.at.insert(i.results[0], (i.results[0], 0));
                    if size <= SIZE {
                        let (size, cells) = (size as i64, vec![]);
                        scan.slots.insert(i.results[0], Slot { size, cells });
                    }
                }
                Op::Binary {
                    op: x::BinaryOp::Padd,
                    a,
                    b: n,
                } => match (scan.at.get(a).copied(), len(n)) {
                    (Some((s, at)), Some(n)) if at.checked_add(n).is_some() => {
                        scan.at.insert(i.results[0], (s, at + n));
                    }
                    _ => scan.drop(*a),
                },
                Op::Load { ty: t, ptr, offset } => {
                    if let Some((s, at)) = scan.place(*ptr) {
                        scan.touch(s, at.saturating_add(*offset), ty(*t));
                    }
                }
                Op::Store { ptr, value, offset } => {
                    scan.drop(*value);
                    match (scan.place(*ptr), types.get(value)) {
                        (Some((s, at)), Some(t)) => {
                            scan.touch(s, at.saturating_add(*offset), ty(*t));
                        }
                        _ => scan.drop(*ptr),
                    }
                }
                Op::Memcpy { dst, src, len: n } => match len(n) {
                    Some(len) if len >= 0 => scan.moves.push(Move {
                        dst: *dst,
                        src: Some(*src),
                        len,
                    }),
                    _ => {
                        scan.drop(*dst);
                        scan.drop(*src);
                    }
                },
                Op::Memset { dst, byte, len: n } => match len(n) {
                    Some(len) if len >= 0 && consts.get(byte) == Some(&0) => {
                        scan.moves.push(Move {
                            dst: *dst,
                            src: None,
                            len,
                        })
                    }
                    _ => scan.drop(*dst),
                },
                op => {
                    for v in op.clone().operands_mut() {
                        scan.drop(*v);
                    }
                }
            }
        }
        for v in b.term.clone().operands_mut() {
            scan.drop(*v);
        }
    }
    // 先让复制的两边一致，再补没有人读写过的字节，补完又要重新对。格只增不减，栈槽只会退出，所以会停。
    let mut fill = false;
    loop {
        let mut changed = false;
        for i in 0..scan.moves.len() {
            changed |= scan.flow(i, fill);
        }
        if !changed && fill {
            break;
        }
        fill = !changed;
    }
    let cells: HashMap<_, _> = scan
        .slots
        .into_iter()
        .map(|(v, mut s)| {
            s.cells.sort_by_key(|c| c.0);
            (v, s.cells)
        })
        .collect();
    let mut zero = HashMap::new();
    for b in blocks {
        for (n, i) in b.insts.iter().enumerate() {
            if let Op::Slot { size, .. } = i.op {
                let v = i.results[0];
                if !cells.contains_key(&v) {
                    let rest = &b.insts[n + 1..];
                    zero.insert(
                        v,
                        unwritten(v, size as i64, rest, &scan.at, &consts, &types),
                    );
                }
            }
        }
    }
    Slots {
        at: scan.at,
        consts,
        cells,
        zero,
    }
}

/// 栈槽 `slot` 里要清零的各段：去掉在这个块里、别人看到它以前就写了的。
fn unwritten(
    slot: Value,
    size: i64,
    rest: &[x::Inst],
    at: &HashMap<Value, (Value, i64)>,
    consts: &HashMap<Value, i128>,
    types: &HashMap<Value, MType>,
) -> Vec<(i64, i64)> {
    let place = |v: &Value| at.get(v).filter(|p| p.0 == slot).map(|p| p.1);
    let mut left = vec![(0, size)];
    for i in rest {
        let (from, len) = match &i.op {
            Op::Binary {
                op: x::BinaryOp::Padd,
                ..
            } if place(&i.results[0]).is_some() => continue,
            Op::Store { ptr, value, offset } if place(value).is_none() => {
                let Some(p) = place(ptr) else { continue };
                let Some(t) = types.get(value) else { break };
                (p.saturating_add(*offset), i64::from(t.bytes()))
            }
            Op::Memcpy { dst, src, len } if place(src).is_none() => {
                let Some(p) = place(dst) else { continue };
                let n = consts.get(len).and_then(|n| i64::try_from(*n).ok());
                let Some(n) = n else { break };
                (p, n)
            }
            op if op.clone().operands_mut().iter().any(|v| place(v).is_some()) => break,
            _ => continue,
        };
        left = left
            .into_iter()
            .flat_map(|(a, b)| [(a, b.min(from)), (a.max(from.saturating_add(len)), b)])
            .filter(|(a, b)| a < b)
            .collect();
    }
    left
}

/// 一条指令的结果各是什么类型。
fn results(unit: &x::Unit, types: &HashMap<Value, MType>, op: &Op) -> Vec<MType> {
    use x::UnaryOp::*;
    use MType::*;
    let same = |v: &Value| types.get(v).copied().into_iter().collect();
    match op {
        Op::Iconst { ty, .. } | Op::Fconst { ty, .. } | Op::Load { ty, .. } => vec![*ty],
        Op::Convert { to, .. } => vec![*to],
        Op::Null | Op::Data(_) | Op::Func(_) | Op::Slot { .. } => vec![Ptr],
        Op::Binary { op, a, .. } => match op {
            x::BinaryOp::Pdiff => vec![I64],
            _ => same(a),
        },
        Op::Unary { op, a } => match op {
            Fpromote => vec![F64],
            Fdemote => vec![F32],
            Ptoi => vec![I64],
            Itop => vec![Ptr],
            _ => same(a),
        },
        Op::Icmp { .. } | Op::Fcmp { .. } => vec![I8],
        Op::Select { a, .. } => same(a),
        Op::Memcmp { .. } => vec![I32],
        Op::Call { func, .. } => rets(unit, func).unwrap_or_default().to_vec(),
        Op::CallPtr { rets, .. } => rets.clone(),
        Op::Host(h) => h.results().to_vec(),
        Op::At { .. } | Op::Store { .. } | Op::Memcpy { .. } | Op::Memset { .. } => vec![],
    }
}

/// 函数或原生函数的返回类型。
pub(super) fn rets<'u>(unit: &'u x::Unit, name: &str) -> Option<&'u [MType]> {
    let native = || unit.externs.iter().find(|e| e.name == name);
    unit.func(name)
        .map(|f| f.rets.as_slice())
        .or_else(|| native().map(|e| e.rets.as_slice()))
}
