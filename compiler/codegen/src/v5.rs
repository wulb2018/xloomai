use super::*;
use cranelift_codegen::ir::{MemFlags, TrapCode, Value};
use x_abi::v5::*;
use x_link::{Extension, Row};

pub(super) fn extension(
    u: &x::Unit,
    s: &x::Strand,
    ids: &Symbols,
    tool_doc: Option<&[u8]>,
) -> Result<Extension> {
    let mut rows = vec![];
    if u.version == x::Version::V0_2 {
        use x_abi::v6;
        rows.push(Row {
            kind: v6::FEATURES,
            key: "v6".into(),
            flags: u32::from(s.stateless),
            ..Row::default()
        });
        for f in &u.funcs {
            let flags = match f.kind {
                x::FuncKind::Entry => v6::ENTRY,
                x::FuncKind::Branch => v6::BRANCH,
                x::FuncKind::Thunk => v6::THUNK,
                kind => match kind.step_use() {
                    Some(x::StepUse::Call) => v6::STEP_CALL,
                    Some(x::StepUse::Branch) => v6::STEP_BRANCH,
                    Some(x::StepUse::Body) => v6::STEP_BODY,
                    _ => continue,
                },
            };
            let layout = f.kind.step_frame().unwrap_or_default();
            rows.push(Row {
                kind: v6::FUNCTION,
                key: f.name.clone(),
                flags,
                a: layout.size.try_into()?,
                b: layout.align.try_into()?,
                entry: Some(ids.funcs[f.name.as_str()]),
                ..Row::default()
            });
        }
        if u.test {
            let header = x::Unit {
                version: u.version,
                name: u.name.clone(),
                test: true,
                types: u.types.clone(),
                ifaces: u.ifaces.clone(),
                targets: u.targets.clone(),
                tests: u.tests.clone(),
                expects: u.expects.clone(),
                ..Default::default()
            };
            rows.push(Row {
                kind: v6::TEST_UNIT,
                key: u.name.clone(),
                value: x::print(&header),
                ..Row::default()
            });
            for t in &u.tests {
                rows.push(Row {
                    kind: v6::TEST_ENTRY,
                    key: t.func.clone(),
                    entry: Some(ids.funcs[t.func.as_str()]),
                    ..Row::default()
                });
            }
        }
        for net in &s.nets {
            rows.push(Row {
                kind: v6::NET,
                key: net.pattern.clone(),
                ..Row::default()
            });
        }
        for key in &s.keys {
            rows.push(Row {
                kind: v6::KEY,
                key: key.name.clone(),
                ..Row::default()
            });
        }
        for listener in &s.listens {
            rows.push(Row {
                kind: v6::LISTEN,
                key: listener.addr.clone(),
                value: listener.key.clone(),
                ..Row::default()
            });
        }
        for k in &s.keeps {
            rows.push(Row {
                kind: v6::KEEP,
                key: k.name.clone(),
                value: format!("{}\0{}", k.ty, k.shape),
                a: k.at.try_into()?,
                b: k.flag.try_into()?,
                entry: Some(ids.funcs[k.out.as_str()]),
                apply: Some(ids.funcs[k.inp.as_str()]),
                ..Row::default()
            });
        }
        for f in &s.fields {
            rows.push(Row {
                kind: v6::STATE,
                key: f.name.clone(),
                value: f.ty.clone(),
                a: f.at.try_into()?,
                ..Row::default()
            });
        }
        for m in &s.migrates {
            rows.push(Row {
                kind: v6::MIGRATE,
                key: m.keep.clone(),
                value: m.shape.clone(),
                entry: Some(ids.funcs[m.func.as_str()]),
                ..Row::default()
            });
        }
    }
    for n in &s.needs {
        rows.push(Row {
            kind: NEED,
            key: n.key.clone(),
            value: n.target.clone(),
            a: n.major as usize,
            flags: u32::from(n.optional) | (u32::from(n.membrane) << 1) | (u32::from(n.many) << 2),
            ..Row::default()
        });
        if n.membrane {
            let m = u
                .membrane(&n.target)
                .context("missing membrane declaration")?;
            rows.push(Row {
                kind: SOURCE,
                key: n.key.clone(),
                value: m.source.clone(),
                ..Row::default()
            });
            for (i, f) in m.fields.iter().enumerate() {
                let occupied = s.writes.iter().any(|r| r.key == n.key && r.name == f.name);
                let access = match f.access {
                    x::Access::Read => 0,
                    x::Access::Write => 1,
                    x::Access::WriteLayered => 3,
                };
                rows.push(Row {
                    kind: FIELD,
                    key: format!("{}.{}", n.key, f.name),
                    value: f.ty.clone(),
                    a: f.offset.try_into()?,
                    b: i,
                    flags: access | (u32::from(occupied) << 2),
                    ..Row::default()
                });
            }
        }
    }
    for g in s.gives.iter().filter(|g| g.many) {
        rows.push(Row {
            kind: x_abi::v6::MANY,
            key: g.key.clone(),
            ..Row::default()
        });
    }
    for a in &s.acts {
        rows.push(Row {
            kind: ACT,
            key: a.key.clone(),
            value: a.name.clone(),
            ..Row::default()
        });
    }
    for d in &s.durings {
        rows.push(Row {
            kind: DURING,
            key: d.path.join(" "),
            a: d.frame.size.try_into()?,
            b: d.frame.align.try_into()?,
            entry: Some(ids.funcs[d.func.as_str()]),
            ..Row::default()
        });
    }
    for t in &s.tools {
        let (entry, apply) = match &t.imp {
            x::ToolImpl::Entry(f) => (f, None),
            x::ToolImpl::Preview { draft, apply } => (draft, Some(ids.funcs[apply.as_str()])),
        };
        let params = t
            .params
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join(", ");
        rows.push(Row {
            kind: TOOL,
            key: t.name.clone(),
            value: format!("({params}) -> {}", t.ret),
            entry: Some(ids.funcs[entry.as_str()]),
            flags: u32::from(apply.is_some()),
            apply,
            ..Row::default()
        });
    }
    if let Some(doc) = tool_doc.filter(|_| u.version == x::Version::V0_2 && !s.tools.is_empty()) {
        rows.push(Row {
            kind: x_abi::v6::TOOL_DOC,
            key: x_abi::v6::TOOL_DOC_KEY.into(),
            value: x_native::hash_sha256(doc)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            ..Row::default()
        });
    }
    // 复用前端的规范类型表，镜像中不携带函数源码。
    let types = x::print(&x::Unit {
        version: u.version,
        name: u.name.clone(),
        library: true,
        types: u.types.clone(),
        ifaces: u.ifaces.iter().filter(|i| i.remote).cloned().collect(),
        ..Default::default()
    });
    Ok(Extension {
        version: s.version,
        state_size: s.state.size.try_into()?,
        state_align: s.state.align.try_into()?,
        types,
        rows,
    })
}

pub(super) fn dispatch(
    module: &ObjectModule,
    b: &mut FunctionBuilder,
    host: Value,
    op: &str,
    operands: &[Value],
    results: &[MType],
) -> Result<Vec<Value>> {
    let opcode = x_abi::v6::opcode(op).with_context(|| format!("unknown host operation {op}"))?;
    ensure!(
        operands.len() <= 6 && results.len() <= 2,
        "too many arguments for ABI v5"
    );
    let flags = MemFlags::new();
    let buf = lower::slot(b, std::mem::size_of::<Args>() as u64, 8)?;
    let zero = b.ins().iconst(I64, 0);
    for i in 0..6 {
        let mut v = operands.get(i).copied().unwrap_or(zero);
        let t = b.func.dfg.value_type(v);
        if t == F32 || t == F64 {
            v = b.ins().bitcast(if t == F32 { I32 } else { I64 }, flags, v);
        }
        if t.bits() < 64 {
            v = b.ins().uextend(I64, v);
        }
        b.ins().store(flags, v, buf, i as i32 * 8);
    }
    let target = b.ins().load(I64, flags, host, 0);
    let id = b.ins().iconst(I32, opcode as i64);
    let sig = b.import_signature(signature(module, &[MType::I32, MType::Ptr], &[MType::I32]));
    let call = b.ins().call_indirect(sig, target, &[host, id, buf]);
    let rc = b.inst_results(call)[0];
    b.ins().trapnz(rc, TrapCode::unwrap_user(1));
    Ok(results
        .iter()
        .enumerate()
        .map(|(i, t)| b.ins().load(ty(*t), flags, buf, i as i32 * 8))
        .collect())
}

/// 循环每隔一会儿来问一次要不要停，要停时不返回。
pub(super) fn pause(module: &mut ObjectModule) -> Result<FuncId> {
    // 寄存器都由它保存，免得循环里别的值为了这次很少发生的调用来回搬。
    ask(
        module,
        "x_native.loop",
        isa::CallConv::PreserveAll,
        "loop",
        None,
    )
}

/// 报告原因，不返回。检查很多，所以每种原因一份，不在每个地方展开。
pub(super) fn fail(module: &mut ObjectModule, n: usize, reason: &str) -> Result<FuncId> {
    let conv = module.isa().default_call_conv();
    ask(
        module,
        &format!("x_native.fail{n}"),
        conv,
        "fail",
        Some(reason),
    )
}

/// 只调用一次宿主的小函数。
fn ask(
    module: &mut ObjectModule,
    name: &str,
    conv: isa::CallConv,
    op: &str,
    text: Option<&str>,
) -> Result<FuncId> {
    let mut ctx = module.make_context();
    ctx.func.signature = signature(module, &[], &[]);
    ctx.func.signature.call_conv = conv;
    let id = module.declare_function(name, Linkage::Local, &ctx.func.signature)?;
    let mut fb = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb);
    let start = b.create_block();
    b.append_block_params_for_function_params(start);
    b.switch_to_block(start);
    let host = b.block_params(start)[0];
    let mut args = vec![];
    if let Some(text) = text {
        args.push(lower::text(module, &mut b, text)?);
        args.push(b.ins().iconst(I64, text.len() as i64));
    }
    dispatch(module, &mut b, host, op, &args, &[])?;
    b.ins().return_(&[]);
    b.seal_all_blocks();
    b.finalize();
    module.define_function(id, &mut ctx)?;
    Ok(id)
}

/// 保留 extern 的函数地址，标量直接返回，多返回值写入结果区。原生实现经宿主表进入，不引入 DLL。
pub(super) fn native(module: &mut ObjectModule, f: &x::Extern) -> Result<FuncId> {
    use MType::*;
    let (args, rets): (&[MType], &[MType]) = match f.name.as_str() {
        "std.fmt.f32" => (&[F32], &[Ptr, I64]),
        "std.text.concat3" => (&[Ptr, I64, Ptr, I64, Ptr, I64], &[Ptr, I64]),
        "native.fmt_f32" => (&[Ptr, F32], &[Ptr, I64]),
        "native.fmt_f64" => (&[Ptr, F64], &[Ptr, I64]),
        "native.str_trim" | "native.str_upper" | "native.str_lower" => {
            (&[Ptr, Ptr, I64], &[Ptr, I64])
        }
        "native.math_sqrt" | "native.math_exp" | "native.math_ln" | "native.math_log10"
        | "native.math_sin" | "native.math_cos" | "native.math_tan" | "native.math_abs" => {
            (&[Ptr, F64], &[F64])
        }
        "native.math_pow" | "native.math_atan2" => (&[Ptr, F64, F64], &[F64]),
        "native.text_decode_lossy" | "native.hash_sha256" => (&[Ptr, Ptr, Ptr], &[]),
        "native.hash_hmac_sha256" => (&[Ptr, Ptr, Ptr, Ptr], &[]),
        "native.text_utf8_ok" | "native.text_float_ok" => (&[Ptr, Ptr], &[I8]),
        "native.text_float_of" => (&[Ptr, Ptr], &[F64]),
        "native.text_is_letter" | "native.text_is_digit" | "native.text_is_space"
        | "native.text_is_upper" | "native.text_is_lower" => (&[Ptr, I32], &[I8]),
        "native.text_graphemes" => (&[Ptr, Ptr], &[Ptr]),
        "native.text_normalize" => (&[Ptr, Ptr, Ptr, I64], &[]),
        "native.time_now_ns" | "native.time_mono_ns" | "native.random_system_seed" => {
            (&[Ptr], &[I64])
        }
        "native.date_offset_at" => (&[Ptr, I64], &[I64]),
        _ => bail!("cannot link external function @{}", f.name),
    };
    ensure!(
        f.params == args && f.rets == rets,
        "wrong signature for native function @{}",
        f.name
    );
    let mut ctx = module.make_context();
    ctx.func.signature = signature(module, args, &f.rets);
    let id = module.declare_function(
        &format!("x_native.{}", f.name),
        Linkage::Local,
        &ctx.func.signature,
    )?;
    let mut fb = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb);
    let start = b.create_block();
    b.append_block_params_for_function_params(start);
    b.switch_to_block(start);
    let p = b.block_params(start).to_vec();
    let multi = rets.len() > 1;
    let operands = &p[1 + usize::from(multi)..];
    let ret = dispatch(module, &mut b, p[0], &f.name, operands, rets)?;
    if multi {
        for (i, v) in ret.into_iter().enumerate() {
            b.ins().store(MemFlags::new(), v, p[1], i as i32 * 8);
        }
        b.ins().return_(&[]);
    } else {
        b.ins().return_(&ret);
    }
    b.seal_all_blocks();
    b.finalize();
    module.define_function(id, &mut ctx)?;
    Ok(id)
}
