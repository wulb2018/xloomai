use super::*;
use cranelift_codegen::ir::{
    condcodes::IntCC, Block, BlockArg, MemFlags, StackSlotData, StackSlotKind, TrapCode, Value,
};
use cranelift_frontend::Variable;
use std::mem::offset_of;
use x::{Host, Op, Term};

struct Body<'a, 'u> {
    module: &'a mut ObjectModule,
    symbols: &'a Symbols<'u>,
    unit: &'u x::Unit,
    host: Value,
    checks: ops::Checks,
    places: &'a mut Places,
    frame: Frame<'u>,
    /// 正在展开的函数，见 [`Body::inline`]。
    inside: Vec<&'u str>,
}

/// 正在翻译的一个函数：外面的，或者在调用处展开的。
struct Frame<'u> {
    blocks: HashMap<&'u str, Block>,
    vals: HashMap<x::Value, Value>,
    slots: regs::Slots,
    /// 放进寄存器的栈槽，每一格（从哪里起）是哪个变量。
    vars: HashMap<x::Value, Vec<(i64, ir::Type, Variable)>>,
    exit: Exit,
}

/// 返回时怎么交出结果。
#[derive(Clone, Copy)]
enum Exit {
    Return,
    /// 写进调用方给的结果区。
    Area(Value),
    /// 展开的：带着结果跳到这个块。
    Join(Block),
}

/// 辅助函数里再展开辅助函数，最多这么多层。
const DEPTH: usize = 3;

/// 每个循环里至少有一个的块：深度优先遍历时又跳回到的、还没有走完的块。
///
/// 降级自己生成的辅助函数（复制、比较、整理映射等）不算：圈数有限，
/// 而且停在半路会留下整理到一半的列表和映射。它们名字以 `x.` 开头，也没有源码位置。
pub(super) fn loops(f: &x::Func) -> HashSet<&str> {
    if helper(f) {
        return HashSet::new();
    }
    heads(f)
}

/// 降级自己生成的辅助函数。
fn helper(f: &x::Func) -> bool {
    let mut ops = f.blocks.iter().flat_map(|b| &b.insts);
    f.name.starts_with("x.") && !ops.any(|i| matches!(i.op, Op::At { .. }))
}

/// 短小的辅助函数，在调用处展开比调用它还省。没有循环，也没有源码位置，断线时报的还是调用处那一行。
pub(super) fn small(f: &x::Func) -> bool {
    let len: usize = f.blocks.iter().map(|b| b.insts.len() + 1).sum();
    len <= 16 && f.kind == x::FuncKind::Local && helper(f) && heads(f).is_empty()
}

fn heads(f: &x::Func) -> HashSet<&str> {
    let mut heads = HashSet::new();
    let targets: HashMap<_, _> = f
        .blocks
        .iter()
        .map(|b| (b.name.as_str(), b.term.targets()))
        .collect();
    // 走过的块，值是有没有走完。
    let mut seen = HashMap::new();
    let mut path: Vec<_> = f
        .blocks
        .first()
        .map(|b| (b.name.as_str(), 0))
        .into_iter()
        .collect();
    while let Some((block, next)) = path.last_mut() {
        seen.entry(*block).or_insert(false);
        let Some(target) = targets[*block].get(*next) else {
            seen.insert(*block, true);
            path.pop();
            continue;
        };
        *next += 1;
        match seen.get(target.block.as_str()) {
            None => path.push((&target.block, 0)),
            Some(false) => {
                heads.insert(target.block.as_str());
            }
            Some(true) => {}
        }
    }
    heads
}

pub(super) fn function<'u>(
    module: &mut ObjectModule,
    symbols: &Symbols<'u>,
    unit: &'u x::Unit,
    f: &'u x::Func,
    loops: &HashSet<&str>,
    places: &mut Places,
    func: &mut ir::Function,
) -> Result<()> {
    let mut fb = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(func, &mut fb);
    let start = b.create_block();
    b.append_block_params_for_function_params(start);
    b.switch_to_block(start);
    let params = b.block_params(start).to_vec();
    let hidden = 1 + usize::from(f.rets.len() > 1);
    let exit = match hidden {
        1 => Exit::Return,
        _ => Exit::Area(params[1]),
    };
    let mut body = Body {
        module,
        symbols,
        unit,
        host: params[0],
        checks: ops::Checks::default(),
        places,
        frame: Frame::empty(exit),
        inside: vec![&f.name],
    };
    body.translate(&mut b, f, &params[hidden..], loops)?;
    for ((reason, place), fail) in std::mem::take(&mut body.checks.0) {
        b.switch_to_block(fail);
        b.set_srcloc(place);
        if symbols.output == Output::V5 {
            let fail = symbols.fail(body.module, reason)?;
            let fail = body.module.declare_func_in_func(fail, b.func);
            b.ins().call(fail, &[body.host]);
            b.ins().trap(TrapCode::unwrap_user(1));
            continue;
        }
        let text = body.text(&mut b, reason)?;
        let len = b.ins().iconst(I64, reason.len() as i64);
        body.fail(&mut b, text, len)?;
    }
    b.seal_all_blocks();
    b.finalize();
    Ok(())
}

fn zero(b: &mut FunctionBuilder, t: ir::Type) -> Value {
    match t {
        F32 => b.ins().f32const(0.0),
        F64 => b.ins().f64const(0.0),
        t => b.ins().iconst(t, 0),
    }
}

// XIR 接受有符号和无符号写法。Cranelift 的窄立即数只保留目标位宽内的位。
fn immediate(n: i128, bits: u32) -> i64 {
    (n & ((1_i128 << bits) - 1)) as i64
}

/// 一段只读文本的地址。
pub(super) fn text(module: &mut ObjectModule, b: &mut FunctionBuilder, s: &str) -> Result<Value> {
    let id = module.declare_anonymous_data(false, false)?;
    let mut desc = DataDescription::new();
    desc.define(s.as_bytes().into());
    module.define_data(id, &desc)?;
    let gv = module.declare_data_in_func(id, b.func);
    Ok(b.ins().global_value(I64, gv))
}

pub(super) fn slot(b: &mut FunctionBuilder, size: u64, align: u64) -> Result<Value> {
    // Win64 栈自然对齐为 16，更高对齐在额外预留的范围内向上取整。
    let extra = if align > 16 { align - 1 } else { 0 };
    let bytes = size
        .max(1)
        .checked_add(extra)
        .context("stack slot length overflow")?;
    ensure!(bytes <= i32::MAX as u64, "stack slot is too large");
    let s = b.create_sized_stack_slot(StackSlotData::new(
        StackSlotKind::ExplicitSlot,
        bytes as u32,
        align.min(16).trailing_zeros() as u8,
    ));
    let ptr = b.ins().stack_addr(I64, s, 0);
    if extra == 0 {
        return Ok(ptr);
    }
    let p = b.ins().iadd_imm(ptr, extra as i64);
    Ok(b.ins().band_imm(p, -(align as i64)))
}

impl Frame<'_> {
    fn empty(exit: Exit) -> Self {
        Frame {
            blocks: HashMap::new(),
            vals: HashMap::new(),
            slots: regs::Slots::default(),
            vars: HashMap::new(),
            exit,
        }
    }
}

impl<'u> Body<'_, 'u> {
    /// 翻译 `f` 的全部块。调用时停在还没有写完的一块，由它跳进入口。
    fn translate(
        &mut self,
        b: &mut FunctionBuilder,
        f: &'u x::Func,
        args: &[Value],
        loops: &HashSet<&str>,
    ) -> Result<()> {
        for block in &f.blocks {
            let id = b.create_block();
            self.frame.blocks.insert(&block.name, id);
            for (v, t) in &block.params {
                let actual = b.append_block_param(id, ty(*t));
                self.frame.vals.insert(*v, actual);
            }
        }
        // 先翻译支配块，允许源文件把循环体、汇合块写在任意位置。
        let order = regs::order(f);
        self.frame.slots = regs::slots(self.unit, &order);
        let entry = order.first().context("missing entry block")?;
        let args: Vec<BlockArg> = args.iter().map(|v| (*v).into()).collect();
        b.ins().jump(self.frame.blocks[entry.name.as_str()], &args);
        let place = b.srcloc();
        for block in order {
            b.switch_to_block(self.frame.blocks[block.name.as_str()]);
            b.set_srcloc(place);
            if loops.contains(block.name.as_str()) {
                self.pause(b)?;
            }
            for inst in &block.insts {
                let results = self
                    .instruction(b, inst)
                    .with_context(|| format!("{} line {}", block.name, inst.pos.line))?;
                ensure!(
                    results.len() == inst.results.len(),
                    "wrong number of instruction results"
                );
                let results = inst.results.iter().copied().zip(results);
                self.frame.vals.extend(results);
            }
            self.terminate(b, &block.term)?;
        }
        Ok(())
    }

    /// 在这里展开 `f`，不调用它。
    fn inline(
        &mut self,
        b: &mut FunctionBuilder,
        f: &'u x::Func,
        args: &[x::Value],
    ) -> Result<Vec<Value>> {
        let args: Vec<_> = args.iter().map(|v| self.frame.vals[v]).collect();
        let join = b.create_block();
        for t in &f.rets {
            b.append_block_param(join, ty(*t));
        }
        let place = b.srcloc();
        let outer = std::mem::replace(&mut self.frame, Frame::empty(Exit::Join(join)));
        self.inside.push(&f.name);
        self.translate(b, f, &args, &HashSet::new())?;
        self.inside.pop();
        self.frame = outer;
        b.switch_to_block(join);
        b.set_srcloc(place);
        Ok(b.block_params(join).to_vec())
    }

    /// 执行到 `slot`：准备好它的地方，都是 0。
    fn open(
        &mut self,
        b: &mut FunctionBuilder,
        s: x::Value,
        size: u64,
        align: u64,
    ) -> Result<Value> {
        let slots = &self.frame.slots;
        if let Some(cells) = slots.cells(s) {
            let mut vars = Vec::new();
            for (at, t) in cells {
                let var = b.declare_var(*t);
                let zero = zero(b, *t);
                b.def_var(var, zero);
                vars.push((*at, *t, var));
            }
            self.frame.vars.insert(s, vars);
            // 没有地址，也没有人用。
            return Ok(b.ins().iconst(I64, 0));
        }
        let p = slot(b, size, align)?;
        for (from, to) in slots.zero(s) {
            mem::zero(b, p, *from, *to);
        }
        Ok(p)
    }

    /// `ptr + offset` 处的变量，和它的类型。不在寄存器里时没有。
    fn var(&self, ptr: x::Value, offset: i64) -> Result<Option<Variable>> {
        let Some((s, at)) = self.frame.slots.place(ptr) else {
            return Ok(None);
        };
        let cells = &self.frame.vars[&s];
        let cell = cells.iter().find(|c| c.0 == at + offset);
        Ok(Some(cell.context("the stack slot has no such cell")?.2))
    }

    /// 从 `ptr` 起 `len` 个字节里的各格，位置从 `ptr` 算起。不在寄存器里时没有。
    fn span(&self, ptr: x::Value, len: i64) -> Option<Vec<(i64, ir::Type, Variable)>> {
        let (s, from) = self.frame.slots.place(ptr)?;
        let cells = self.frame.vars[&s].iter();
        let cells = cells.map(|(at, t, var)| (at - from, *t, *var));
        Some(cells.filter(|c| (0..len).contains(&c.0)).collect())
    }

    fn copy(&mut self, b: &mut FunctionBuilder, dst: x::Value, src: x::Value, len: x::Value) {
        let n = self.frame.slots.len(len);
        let (d, s) = (self.frame.vals[&dst], self.frame.vals[&src]);
        let (to, from) = match n {
            Some(n) => (self.span(dst, n), self.span(src, n)),
            None => (None, None),
        };
        match (to, from) {
            (None, None) => mem::copy(b, d, s, self.frame.vals[&len], n),
            (Some(to), None) => {
                for (at, t, var) in to {
                    let v = mem::load(b, t, s, at);
                    b.def_var(var, v);
                }
            }
            (None, Some(from)) => {
                for (at, _, var) in from {
                    let v = b.use_var(var);
                    mem::store(b, v, d, at);
                }
            }
            // 两边的格一样，见 `regs`。
            (Some(to), Some(from)) => {
                debug_assert_eq!(to.len(), from.len());
                for ((.., to), (.., from)) in to.into_iter().zip(from) {
                    let v = b.use_var(from);
                    b.def_var(to, v);
                }
            }
        }
    }

    /// 宿主要问时才调用它，平时只多读一次内存。
    fn pause(&mut self, b: &mut FunctionBuilder) -> Result<()> {
        let pause = self.symbols.pause.context("missing loop check")?;
        let at = offset_of!(x_abi::v5::Host, tick) as i64;
        let at = b.ins().iadd_imm(self.host, at);
        // 别的线程会写它，每圈都要重新读。
        let tick = b.ins().atomic_load(I32, MemFlags::trusted(), at);
        let (ask, go) = (b.create_block(), b.create_block());
        b.set_cold_block(ask);
        b.ins().brif(tick, ask, &[], go, &[]);
        b.switch_to_block(ask);
        let pause = self.module.declare_func_in_func(pause, b.func);
        b.ins().call(pause, &[self.host]);
        b.ins().jump(go, &[]);
        b.switch_to_block(go);
        Ok(())
    }

    fn instruction(&mut self, b: &mut FunctionBuilder, inst: &'u x::Inst) -> Result<Vec<Value>> {
        let v = |i: &x::Value| self.frame.vals[i];
        let result = match &inst.op {
            Op::Iconst { ty: t, value } => b.ins().iconst(ty(*t), immediate(*value, t.bytes() * 8)),
            Op::Fconst {
                ty: MType::F32,
                value,
            } => b.ins().f32const(*value as f32),
            Op::Fconst { value, .. } => b.ins().f64const(*value),
            Op::Null => b.ins().iconst(I64, 0),
            Op::Data(name) => {
                let gv = self
                    .module
                    .declare_data_in_func(self.symbols.data[name.as_str()], b.func);
                b.ins().global_value(I64, gv)
            }
            Op::Func(name) => {
                let f = self
                    .module
                    .declare_func_in_func(self.symbols.funcs[name.as_str()], b.func);
                b.ins().func_addr(I64, f)
            }
            // 源码位置（xir.md 13.12）。
            Op::At { file, line } => {
                b.set_srcloc(self.places.id(*file, *line));
                return Ok(vec![]);
            }
            Op::Slot { size, align } => self.open(b, inst.results[0], *size, *align)?,
            Op::Binary { op, a, b: c } => self.checks.binary(b, *op, v(a), v(c)),
            Op::Unary { op, a } => self.checks.unary(b, *op, v(a)),
            Op::Convert { op, to, a } => self.checks.convert(b, *op, ty(*to), v(a)),
            Op::Icmp { cond, a, b: c } => b.ins().icmp(ops::int(*cond), v(a), v(c)),
            Op::Fcmp { cond, a, b: c } => b.ins().fcmp(ops::float(*cond), v(a), v(c)),
            Op::Select { cond, a, b: c } => b.ins().select(v(cond), v(a), v(c)),
            Op::Load { ty: t, ptr, offset } => match self.var(*ptr, *offset)? {
                Some(var) => b.use_var(var),
                None => mem::load(b, ty(*t), v(ptr), *offset),
            },
            Op::Store { ptr, value, offset } => {
                match self.var(*ptr, *offset)? {
                    Some(var) => b.def_var(var, v(value)),
                    None => mem::store(b, v(value), v(ptr), *offset),
                }
                return Ok(vec![]);
            }
            Op::Memcpy { dst, src, len } => {
                self.copy(b, *dst, *src, *len);
                return Ok(vec![]);
            }
            Op::Memset { dst, byte, len } => {
                let n = self.frame.slots.len(*len);
                if let Some(cells) = n.and_then(|n| self.span(*dst, n)) {
                    // 放进寄存器的只会整段清零，见 `regs`。
                    for (_, t, var) in cells {
                        let zero = zero(b, t);
                        b.def_var(var, zero);
                    }
                } else if let (Some(n @ 0..), Some(0)) = (n, self.frame.slots.len(*byte)) {
                    mem::zero(b, v(dst), 0, n);
                } else {
                    mem::fill(b, v(dst), v(byte), v(len));
                }
                return Ok(vec![]);
            }
            Op::Memcmp { a, b: c, len } => mem::compare(b, v(a), v(c), v(len)),
            // 处理器有现成的指令，不用去问宿主。签名在 `v5::native` 里核对过。
            Op::Call { func, args }
                if self.symbols.output == Output::V5 && func == "native.math_sqrt" =>
            {
                b.ins().sqrt(v(&args[1]))
            }
            Op::Call { func, args } => {
                if let Some(f) = self.symbols.small.get(func.as_str()) {
                    if self.inside.len() <= DEPTH && !self.inside.contains(&func.as_str()) {
                        return self.inline(b, f, args);
                    }
                }
                let rets = regs::rets(self.unit, func).context("unknown function")?;
                let f = self
                    .module
                    .declare_func_in_func(self.symbols.funcs[func.as_str()], b.func);
                return self.call(b, rets, args, |b, params| b.ins().call(f, params));
            }
            Op::CallPtr {
                params,
                rets,
                callee,
                args,
            } => {
                let sig = b.import_signature(signature(self.module, params, rets));
                let target = v(callee);
                return self.call(b, rets, args, |b, params| {
                    b.ins().call_indirect(sig, target, params)
                });
            }
            Op::Host(h) => return self.host_call(b, h),
        };
        Ok(vec![result])
    }

    fn call(
        &self,
        b: &mut FunctionBuilder,
        rets: &[MType],
        args: &[x::Value],
        emit: impl FnOnce(&mut FunctionBuilder, &[Value]) -> ir::Inst,
    ) -> Result<Vec<Value>> {
        let mut params = vec![self.host];
        if rets.len() > 1 {
            params.push(slot(b, rets.len() as u64 * 8, 8)?);
        }
        params.extend(args.iter().map(|v| self.frame.vals[v]));
        let inst = emit(b, &params);
        if rets.len() > 1 {
            return Ok(rets
                .iter()
                .enumerate()
                .map(|(i, &t)| {
                    b.ins()
                        .load(ty(t), MemFlags::new(), params[1], (i * 8) as i32)
                })
                .collect());
        }
        Ok(b.inst_results(inst).to_vec())
    }

    fn target(&self, t: &x::Target) -> (Block, Vec<BlockArg>) {
        (
            self.frame.blocks[t.block.as_str()],
            t.args.iter().map(|v| self.frame.vals[v].into()).collect(),
        )
    }

    fn terminate(&mut self, b: &mut FunctionBuilder, term: &Term) -> Result<()> {
        match term {
            Term::Jump(t) => {
                let (block, args) = self.target(t);
                b.ins().jump(block, &args);
            }
            Term::Brif { cond, then, other } => {
                let (yes, a) = self.target(then);
                let (no, c) = self.target(other);
                b.ins().brif(self.frame.vals[cond], yes, &a, no, &c);
            }
            Term::Switch {
                value,
                default,
                cases,
            } => {
                let x = self.frame.vals[value];
                let bits = b.func.dfg.value_type(x).bits();
                let mut seen = HashSet::new();
                for (n, t) in cases {
                    let pattern = immediate(*n, bits);
                    ensure!(
                        seen.insert(pattern),
                        "`switch` cases are duplicated after truncation to {bits} bits"
                    );
                    let (target, args) = self.target(t);
                    let next = b.create_block();
                    let eq = b.ins().icmp_imm(IntCC::Equal, x, pattern);
                    b.ins().brif(eq, target, &args, next, &[]);
                    b.switch_to_block(next);
                }
                let (block, args) = self.target(default);
                b.ins().jump(block, &args);
            }
            Term::Return(values) => {
                let values: Vec<_> = values.iter().map(|v| self.frame.vals[v]).collect();
                match self.frame.exit {
                    Exit::Return => {
                        b.ins().return_(&values);
                    }
                    Exit::Area(out) => {
                        for (i, v) in values.into_iter().enumerate() {
                            mem::store(b, v, out, i as i64 * 8);
                        }
                        b.ins().return_(&[]);
                    }
                    Exit::Join(block) => {
                        let args: Vec<BlockArg> = values.into_iter().map(Into::into).collect();
                        b.ins().jump(block, &args);
                    }
                }
            }
            Term::Fail { text, len } => {
                self.fail(b, self.frame.vals[text], self.frame.vals[len])?
            }
            Term::Cancel => {
                ensure!(
                    self.symbols.output != Output::V4,
                    "`cancel` needs the non-local exit of ABI v5"
                );
                self.adapter(b, "cancel", &[], &[])?;
                b.ins().trap(TrapCode::unwrap_user(1));
            }
        }
        Ok(())
    }
}

impl Body<'_, '_> {
    // COFF 中保留有类型的静态适配符号。它们由后续的 ABI v5 支撑层在镜像内解析。
    fn adapter(
        &mut self,
        b: &mut FunctionBuilder,
        op: &str,
        operands: &[Value],
        results: &[MType],
    ) -> Result<Vec<Value>> {
        if self.symbols.output == Output::V5 {
            return v5::dispatch(self.module, b, self.host, op, operands, results);
        }
        let mut args = vec![self.host];
        args.extend_from_slice(operands);
        let mut sig = self.module.make_signature();
        sig.params.extend(
            args.iter()
                .map(|&v| AbiParam::new(b.func.dfg.value_type(v))),
        );
        sig.returns
            .extend(results.iter().map(|&t| AbiParam::new(ty(t))));
        let id = self
            .module
            .declare_function(&format!("x_host_v5.{op}"), Linkage::Import, &sig)?;
        let f = self.module.declare_func_in_func(id, b.func);
        let call = b.ins().call(f, &args);
        Ok(b.inst_results(call).to_vec())
    }

    fn text(&mut self, b: &mut FunctionBuilder, s: &str) -> Result<Value> {
        text(self.module, b, s)
    }

    fn fail(&mut self, b: &mut FunctionBuilder, text: Value, len: Value) -> Result<()> {
        if self.symbols.output == Output::V4 {
            // v4 以日志保留原因，随后由宿主的故障边界接管，不能从 local 正常返回。
            self.log_v4(b, text, len)?;
        } else {
            self.adapter(b, "fail", &[text, len], &[])?;
        }
        b.ins().trap(TrapCode::unwrap_user(1));
        Ok(())
    }

    fn log_v4(&mut self, b: &mut FunctionBuilder, text: Value, len: Value) -> Result<()> {
        // Win64 按地址传递 16 字节的 XStr，调用方保证这份副本按 16 对齐。
        let message = slot(b, 16, 16)?;
        let flags = MemFlags::new();
        b.ins()
            .store(flags, text, message, offset_of!(x_abi::XStr, ptr) as i32);
        b.ins()
            .store(flags, len, message, offset_of!(x_abi::XStr, len) as i32);
        let ctx = b.ins().load(
            I64,
            flags,
            self.host,
            offset_of!(x_abi::HostApi, ctx) as i32,
        );
        let log = b.ins().load(
            I64,
            flags,
            self.host,
            offset_of!(x_abi::HostApi, log) as i32,
        );
        let sig = b.import_signature(signature(self.module, &[MType::Ptr], &[]));
        b.ins().call_indirect(sig, log, &[ctx, message]);
        Ok(())
    }

    fn host_call(&mut self, b: &mut FunctionBuilder, h: &Host) -> Result<Vec<Value>> {
        if self.symbols.output == Output::V4 {
            let Host::Log { text, len } = h else {
                bail!("{} needs ABI v5", h.name())
            };
            self.log_v4(b, self.frame.vals[text], self.frame.vals[len])?;
            return Ok(vec![]);
        }
        let mut args = Vec::new();
        let mut index = |n: Option<usize>| -> Result<()> {
            let id = u32::try_from(n.context("missing dependency or member index")?)?;
            args.push(b.ins().iconst(I32, i64::from(id)));
            Ok(())
        };
        match h {
            Host::TestWeave { target, key, .. } => {
                index(self.unit.targets.iter().position(|t| t.name == *target))?;
                let key = key.as_deref().unwrap_or("");
                args.push(self.text(b, key)?);
                args.push(b.ins().iconst(I64, i64::try_from(key.len())?));
            }
            Host::TestTool { target, .. } | Host::TestDraft { target, .. } => {
                let n = self
                    .unit
                    .targets
                    .iter()
                    .position(|t| t.name == target.key)
                    .context("undeclared test target")?;
                let tools = &self.unit.targets[n].tools;
                let tool = tools.iter().position(|t| t.name == target.name);
                if let Host::TestDraft { .. } = h {
                    // 草稿的编号多占一个字，目标和工具的序号就合用一个字。
                    let tool = u32::try_from(tool.context("the test target has no such tool")?)?;
                    let both = (u64::from(tool) << 32) | u64::from(u32::try_from(n)?);
                    args.push(b.ins().iconst(I64, both as i64));
                } else {
                    index(Some(n))?;
                    index(tool)?;
                }
            }
            Host::TestServe {
                target,
                key,
                member,
                ..
            } => {
                let n = self
                    .unit
                    .targets
                    .iter()
                    .position(|t| t.name == *target)
                    .context("undeclared test target")?;
                let t = &self.unit.targets[n];
                let k = t
                    .gives
                    .iter()
                    .position(|g| g.key == *key)
                    .context("the test target does not provide this key")?;
                let m = self
                    .unit
                    .iface(&t.gives[k].iface)
                    .and_then(|i| i.member_index(member))
                    .context("undeclared test member")?;
                index(Some(n))?;
                // 等待格计入六个字。给定目标内的 give 和成员共用一个字。
                let packed = (u64::from(u32::try_from(k)?) << 32) | u64::from(u32::try_from(m)?);
                args.push(b.ins().iconst(I64, packed as i64));
            }
            Host::ExpectFail { id, .. } => args.push(b.ins().iconst(I64, *id as i64)),
            Host::Provide { key, .. } => index(self.unit.give_index(key))?,
            Host::Call { target, .. }
            | Host::Act { target, .. }
            | Host::ManyCall { target, .. }
            | Host::FieldRead { target, .. }
            | Host::FieldWrite { target, .. }
            | Host::FieldWait { target, .. } => {
                let n = self
                    .unit
                    .need_index(&target.key)
                    .context("undeclared dependency")?;
                let need = &strand_header(self.unit)?.needs[n];
                index(Some(n))?;
                if need.membrane {
                    index(
                        self.unit
                            .membrane(&need.target)
                            .and_then(|m| m.field_index(&target.name)),
                    )?;
                } else {
                    index(
                        self.unit
                            .iface(&need.target)
                            .and_then(|i| i.member_index(&target.name)),
                    )?;
                }
            }
            Host::Many { key } => index(self.unit.need_index(key))?,
            Host::Replace { keys, .. } => {
                // 键的个数不定，连成一段文本。键是标识符，不会含空格。
                let keys = keys.join(" ");
                args.push(self.text(b, &keys)?);
                args.push(b.ins().iconst(I64, i64::try_from(keys.len())?));
            }
            Host::Plug { inserts, .. } => {
                let kinds: Vec<_> = inserts
                    .iter()
                    .map(|insert| if *insert { "insert" } else { "retire" })
                    .collect();
                let kinds = kinds.join(" ");
                args.push(self.text(b, &kinds)?);
                args.push(b.ins().iconst(I64, i64::try_from(kinds.len())?));
            }
            _ => {}
        }
        args.extend(h.operands().iter().map(|(v, _)| self.frame.vals[v]));
        let name = h.name().trim_start_matches("host.");
        if h.cell().is_some() {
            self.adapter(b, &format!("{name}.wait"), &args, h.results())
        } else {
            self.adapter(b, name, &args, h.results())
        }
    }
}
