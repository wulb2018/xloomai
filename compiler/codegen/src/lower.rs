use super::*;
use cranelift_codegen::ir::{
    condcodes::IntCC, Block, BlockArg, MemFlags, StackSlotData, StackSlotKind, TrapCode, Value,
};
use std::mem::offset_of;
use x::{Host, Op, Term};

struct Body<'a, 'u> {
    module: &'a mut ObjectModule,
    symbols: &'a Symbols<'u>,
    unit: &'u x::Unit,
    blocks: HashMap<&'u str, Block>,
    vals: HashMap<x::Value, Value>,
    host: Value,
    output: Option<Value>,
    checks: ops::Checks,
}

/// 每个循环里至少有一个的块：深度优先遍历时又跳回到的、还没有走完的块。
///
/// 降级自己生成的辅助函数（复制、比较、整理映射等）不算：圈数有限，
/// 而且停在半路会留下整理到一半的列表和映射。它们名字以 `x.` 开头，也没有源码位置。
pub(super) fn loops(f: &x::Func) -> HashSet<&str> {
    let mut heads = HashSet::new();
    let mut ops = f.blocks.iter().flat_map(|b| &b.insts);
    if f.name.starts_with("x.") && !ops.any(|i| matches!(i.op, Op::At { .. })) {
        return heads;
    }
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

pub(super) fn function(
    module: &mut ObjectModule,
    symbols: &Symbols,
    unit: &x::Unit,
    f: &x::Func,
    loops: &HashSet<&str>,
    places: &mut Places,
    func: &mut ir::Function,
) -> Result<()> {
    let mut fb = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(func, &mut fb);
    let mut blocks = HashMap::new();
    let mut vals = HashMap::new();
    for (i, block) in f.blocks.iter().enumerate() {
        let id = b.create_block();
        blocks.insert(block.name.as_str(), id);
        if i == 0 {
            b.append_block_params_for_function_params(id);
            let hidden = 1 + usize::from(f.rets.len() > 1);
            for ((v, _), actual) in block.params.iter().zip(&b.block_params(id)[hidden..]) {
                vals.insert(*v, *actual);
            }
        } else {
            for (v, t) in &block.params {
                vals.insert(*v, b.append_block_param(id, ty(*t)));
            }
        }
    }
    let entry = f.blocks.first().context("没有入口块")?;
    let params = b.block_params(blocks[entry.name.as_str()]);
    let mut body = Body {
        module,
        symbols,
        unit,
        blocks,
        vals,
        host: params[0],
        checks: ops::Checks::default(),
        output: (f.rets.len() > 1).then(|| params[1]),
    };
    // 先翻译支配块，允许源文件把循环体、汇合块写在任意位置。
    let by_name: HashMap<_, _> = f
        .blocks
        .iter()
        .map(|block| (block.name.as_str(), block))
        .collect();
    let mut seen = HashSet::new();
    let mut stack = vec![entry];
    while let Some(block) = stack.pop() {
        if !seen.insert(&block.name) {
            continue;
        }
        b.switch_to_block(body.blocks[block.name.as_str()]);
        b.set_srcloc(Default::default());
        if loops.contains(block.name.as_str()) {
            body.pause(&mut b)?;
        }
        for inst in &block.insts {
            if let Op::At { file, line } = inst.op {
                b.set_srcloc(places.id(file, line));
            }
            let results = body
                .instruction(&mut b, &inst.op)
                .with_context(|| format!("{} 第 {} 行", block.name, inst.pos.line))?;
            ensure!(results.len() == inst.results.len(), "指令结果数量不匹配");
            body.vals.extend(inst.results.iter().copied().zip(results));
        }
        body.terminate(&mut b, &block.term)?;
        for target in block.term.targets().into_iter().rev() {
            stack.push(by_name[target.block.as_str()]);
        }
    }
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
    let bytes = size.max(1).checked_add(extra).context("栈槽长度溢出")?;
    ensure!(bytes <= i32::MAX as u64, "栈槽过大");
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

// 不引入 CRT。长度为零时不访问地址，memcmp 按无符号字节比较。
enum Memory {
    Copy(Value),
    Set(Value),
    Compare(Value),
}

fn memory(b: &mut FunctionBuilder, dst: Value, n: Value, op: Memory) -> Vec<Value> {
    let head = b.create_block();
    let body = b.create_block();
    let done = b.create_block();
    let i = b.append_block_param(head, I64);
    let compare = matches!(op, Memory::Compare(_));
    if compare {
        b.append_block_param(done, I32);
    }
    let zero = b.ins().iconst(I64, 0);
    let equal = b.ins().iconst(I32, 0);
    let args = if compare {
        vec![BlockArg::Value(equal)]
    } else {
        vec![]
    };
    b.ins().jump(head, &[zero.into()]);
    b.switch_to_block(head);
    let more = b.ins().icmp(IntCC::UnsignedLessThan, i, n);
    b.ins().brif(more, body, &[], done, &args);
    b.switch_to_block(body);
    let at = b.ins().iadd(dst, i);
    let flags = MemFlags::new();
    let next = b.ins().iadd_imm(i, 1);
    match op {
        Memory::Set(byte) => {
            b.ins().store(flags, byte, at, 0);
        }
        Memory::Copy(src) | Memory::Compare(src) => {
            let p = b.ins().iadd(src, i);
            let byte = b.ins().load(I8, flags, p, 0);
            if compare {
                let a = b.ins().load(I8, flags, at, 0);
                let lt = b.ins().icmp(IntCC::UnsignedLessThan, a, byte);
                let ne = b.ins().icmp(IntCC::NotEqual, a, byte);
                let neg = b.ins().iconst(I32, i64::from(u32::MAX));
                let pos = b.ins().iconst(I32, 1);
                let result = b.ins().select(lt, neg, pos);
                b.ins()
                    .brif(ne, done, &[result.into()], head, &[next.into()]);
            } else {
                b.ins().store(flags, byte, at, 0);
            }
        }
    }
    if !compare {
        b.ins().jump(head, &[next.into()]);
    }
    b.switch_to_block(done);
    b.block_params(done).to_vec()
}

impl Body<'_, '_> {
    /// 宿主要问时才调用它，平时只多读一次内存。
    fn pause(&mut self, b: &mut FunctionBuilder) -> Result<()> {
        let pause = self.symbols.pause.context("缺少循环的检查")?;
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

    fn instruction(&mut self, b: &mut FunctionBuilder, op: &Op) -> Result<Vec<Value>> {
        let v = |i: &x::Value| self.vals[i];
        let result = match op {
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
            // 源码位置（xir.md 13.12），排期 Q2：现在还没有写进镜像。
            Op::At { .. } => return Ok(Vec::new()),
            Op::Slot { size, align } => {
                let p = slot(b, *size, *align)?;
                let n = b.ins().iconst(I64, *size as i64);
                let zero = b.ins().iconst(I8, 0);
                memory(b, p, n, Memory::Set(zero));
                p
            }
            Op::Binary { op, a, b: c } => self.checks.binary(b, *op, v(a), v(c)),
            Op::Unary { op, a } => self.checks.unary(b, *op, v(a)),
            Op::Convert { op, to, a } => self.checks.convert(b, *op, ty(*to), v(a)),
            Op::Icmp { cond, a, b: c } => b.ins().icmp(ops::int(*cond), v(a), v(c)),
            Op::Fcmp { cond, a, b: c } => b.ins().fcmp(ops::float(*cond), v(a), v(c)),
            Op::Select { cond, a, b: c } => b.ins().select(v(cond), v(a), v(c)),
            Op::Load { ty: t, ptr, offset } => {
                let p = b.ins().iadd_imm(v(ptr), *offset);
                b.ins().load(ty(*t), MemFlags::new(), p, 0)
            }
            Op::Store { ptr, value, offset } => {
                let p = b.ins().iadd_imm(v(ptr), *offset);
                b.ins().store(MemFlags::new(), v(value), p, 0);
                return Ok(vec![]);
            }
            Op::Memcpy { dst, src, len } => {
                return Ok(memory(b, v(dst), v(len), Memory::Copy(v(src))))
            }
            Op::Memset { dst, byte, len } => {
                return Ok(memory(b, v(dst), v(len), Memory::Set(v(byte))))
            }
            Op::Memcmp { a, b: c, len } => {
                return Ok(memory(b, v(a), v(len), Memory::Compare(v(c))))
            }
            Op::Call { func, args } => {
                let rets = self
                    .unit
                    .func(func)
                    .map(|f| &f.rets)
                    .or_else(|| {
                        self.unit
                            .externs
                            .iter()
                            .find(|f| f.name == *func)
                            .map(|f| &f.rets)
                    })
                    .context("未知函数")?;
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
        params.extend(args.iter().map(|v| self.vals[v]));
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
            self.blocks[t.block.as_str()],
            t.args.iter().map(|v| self.vals[v].into()).collect(),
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
                b.ins().brif(self.vals[cond], yes, &a, no, &c);
            }
            Term::Switch {
                value,
                default,
                cases,
            } => {
                let x = self.vals[value];
                let bits = b.func.dfg.value_type(x).bits();
                let mut seen = HashSet::new();
                for (n, t) in cases {
                    let pattern = immediate(*n, bits);
                    ensure!(seen.insert(pattern), "switch 的分支在 {bits} 位截断后重复");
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
                if let Some(out) = self.output {
                    for (i, v) in values.iter().enumerate() {
                        b.ins()
                            .store(MemFlags::new(), self.vals[v], out, (i * 8) as i32);
                    }
                    b.ins().return_(&[]);
                } else {
                    let args: Vec<_> = values.iter().map(|v| self.vals[v]).collect();
                    b.ins().return_(&args);
                }
            }
            Term::Fail { text, len } => self.fail(b, self.vals[text], self.vals[len])?,
            Term::Cancel => {
                ensure!(
                    self.symbols.output != Output::V4,
                    "cancel 需要 ABI v5 的非局部出口"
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
                bail!("{} 需要 ABI v5", h.name())
            };
            self.log_v4(b, self.vals[text], self.vals[len])?;
            return Ok(vec![]);
        }
        let mut args = Vec::new();
        let mut index = |n: Option<usize>| -> Result<()> {
            let id = u32::try_from(n.context("缺少依赖或成员序号")?)?;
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
                    .context("测试目标未声明")?;
                let tools = &self.unit.targets[n].tools;
                let tool = tools.iter().position(|t| t.name == target.name);
                if let Host::TestDraft { .. } = h {
                    // 草稿的编号多占一个字，目标和工具的序号就合用一个字。
                    let tool = u32::try_from(tool.context("测试目标没有这个工具")?)?;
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
                    .context("测试目标未声明")?;
                let t = &self.unit.targets[n];
                let k = t
                    .gives
                    .iter()
                    .position(|g| g.key == *key)
                    .context("测试目标未提供键")?;
                let m = self
                    .unit
                    .iface(&t.gives[k].iface)
                    .and_then(|i| i.member_index(member))
                    .context("测试成员未声明")?;
                index(Some(n))?;
                // 等待格计入六个字。给定目标内的 give 和成员共用一个字。
                let packed = (u64::from(u32::try_from(k)?) << 32) | u64::from(u32::try_from(m)?);
                args.push(b.ins().iconst(I64, packed as i64));
            }
            Host::ExpectFail { id, .. } => args.push(b.ins().iconst(I64, *id as i64)),
            Host::Provide { key, .. } => index(self.unit.give_index(key))?,
            Host::Call { target, .. }
            | Host::Act { target, .. }
            | Host::FieldRead { target, .. }
            | Host::FieldWrite { target, .. }
            | Host::FieldWait { target, .. } => {
                let n = self
                    .unit
                    .need_index(&target.key)
                    .context("没有声明的依赖")?;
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
            Host::Replace { keys, .. } => {
                // 键的个数不定，连成一段文本。键是标识符，不会含空格。
                let keys = keys.join(" ");
                args.push(self.text(b, &keys)?);
                args.push(b.ins().iconst(I64, i64::try_from(keys.len())?));
            }
            _ => {}
        }
        args.extend(h.operands().iter().map(|(v, _)| self.vals[v]));
        let name = h.name().trim_start_matches("host.");
        if h.cell().is_some() {
            self.adapter(b, &format!("{name}.wait"), &args, h.results())
        } else {
            self.adapter(b, name, &args, h.results())
        }
    }
}
