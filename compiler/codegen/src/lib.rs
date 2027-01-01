//! 生成 Windows x64 COFF 或可织入的 ABI v5 镜像。保留 v4 子集构建。
#![forbid(unsafe_code)]

mod lower;
mod mem;
mod ops;
mod places;
mod regs;
mod v5;

use anyhow::{bail, ensure, Context, Result};
use cranelift_codegen::{
    ir::{self, types::*, AbiParam, InstBuilder},
    isa,
    settings::{self, Configurable},
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{default_libcall_names, DataDescription, DataId, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use places::Places;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::Path,
};
use x_xir::{self as x, MType};

pub fn read_unit(text: &str) -> Result<x::Unit> {
    let (unit, diags) = x::check(text);
    diagnostics(diags)?;
    Ok(unit)
}

fn diagnostics(diags: Vec<x::Diag>) -> Result<()> {
    if !diags.is_empty() {
        bail!(
            "{}",
            diags
                .iter()
                .map(|d| format!("{}:{} {} {}", d.line, d.col, d.code, d.message))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    Ok(())
}

/// 编译全部函数，保留尚未链接的原生函数和 v5 宿主适配符号。
pub fn object(unit: &x::Unit) -> Result<Vec<u8>> {
    compile(unit, Output::Object, None)
}

/// 生成 ABI v5 线镜像。等于不带工具说明的 [`build_with_tools`]。
pub fn build(unit: &x::Unit, out: &Path) -> Result<()> {
    build_with_tools(unit, out, None)
}

/// 同 [`build`]，并在镜像里记下工具说明的摘要，宿主织入时用它核对旁边的 `单元名.tools.json`。
/// `tool_doc` 要和写进那个文件的字节完全一样，包括末尾的换行。写文件由调用方做。
/// 线没有工具，或者单元是 XIR 0.1（ABI v5 没有这种表项）时不记。
pub fn build_with_tools(unit: &x::Unit, out: &Path, tool_doc: Option<&[u8]>) -> Result<()> {
    x_link::link(&compile(unit, Output::V5, tool_doc)?, out)
}

pub fn build_v4(unit: &x::Unit, out: &Path) -> Result<()> {
    x_link::link(&compile(unit, Output::V4, None)?, out)
}

#[derive(Clone, Copy, PartialEq)]
enum Output {
    Object,
    V4,
    V5,
}

fn ty(t: MType) -> ir::Type {
    match t {
        MType::I8 => I8,
        MType::I16 => I16,
        MType::I32 => I32,
        MType::I64 | MType::Ptr => I64,
        MType::F32 => F32,
        MType::F64 => F64,
    }
}

// host 固定排第一。多返回值的第二个隐含参数指向每项 8 字节的结果区，
// 适用于 local、call_ptr 和需要同一约定的原生适配函数。
fn signature(module: &ObjectModule, args: &[MType], rets: &[MType]) -> ir::Signature {
    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(I64));
    if let [t] = rets {
        sig.returns.push(AbiParam::new(ty(*t)));
    } else if rets.len() > 1 {
        sig.params.push(AbiParam::new(I64));
    }
    sig.params
        .extend(args.iter().map(|&t| AbiParam::new(ty(t))));
    sig
}

struct Symbols<'a> {
    funcs: HashMap<&'a str, FuncId>,
    data: HashMap<&'a str, DataId>,
    /// 在调用处展开的函数，见 [`lower::small`]。
    small: HashMap<&'a str, &'a x::Func>,
    /// 循环用的，见 [`v5::pause`]。没有循环时没有。
    pause: Option<FuncId>,
    /// 报告一种原因的函数，见 [`v5::fail`]。
    fails: RefCell<HashMap<&'static str, FuncId>>,
    output: Output,
}
impl Symbols<'_> {
    fn fail(&self, module: &mut ObjectModule, reason: &'static str) -> Result<FuncId> {
        let mut fails = self.fails.borrow_mut();
        if let Some(id) = fails.get(reason) {
            return Ok(*id);
        }
        let id = v5::fail(module, fails.len(), reason)?;
        fails.insert(reason, id);
        Ok(id)
    }
}

fn strand_header(unit: &x::Unit) -> Result<&x::Strand> {
    unit.strand
        .as_ref()
        .context("a library unit can only produce `.obj`, not a linked `.xs`")
}

fn compile(unit: &x::Unit, output: Output, tool_doc: Option<&[u8]>) -> Result<Vec<u8>> {
    ensure!(
        output != Output::V4 || unit.version == x::Version::V0_1,
        "X1013 XIR 0.2 needs ABI v6"
    );
    diagnostics(x::verify(unit))?;
    // 测试单元无状态，复用线镜像的装载和重定位。每次只激活一个测试。
    let test_image;
    let image = if unit.test && output == Output::V5 {
        let first = unit.tests.first().context("the test unit has no entry")?;
        let mut frame = x::Frame { size: 32, align: 8 };
        for t in &unit.tests {
            let f = unit
                .funcs
                .iter()
                .find(|f| f.name == t.func)
                .context("missing test entry")?;
            let layout = f
                .kind
                .step_frame()
                .context("the test entry has no frame layout")?;
            frame.size = frame.size.max(layout.size);
            frame.align = frame.align.max(layout.align);
        }
        test_image = x::Strand {
            name: unit.name.clone(),
            version: 1,
            state: x::Frame { size: 0, align: 1 },
            weave: Some(x::Step {
                func: first.func.clone(),
                frame,
                pos: first.pos,
            }),
            ..Default::default()
        };
        Some(&test_image)
    } else if output == Output::V4 {
        let strand = strand_header(unit)?;
        let mut missing = Vec::new();
        if strand.version != 1 {
            missing.push("strand version");
        }
        if strand.state.size != 0 {
            missing.push("state");
        }
        if !strand.tools.is_empty() {
            missing.push("tool");
        }
        if !strand.durings.is_empty() {
            missing.push("during");
        }
        if !strand.gives.is_empty() {
            missing.push("give");
        }
        if !strand.acts.is_empty() {
            missing.push("act");
        }
        if !strand.writes.is_empty() || strand.needs.iter().any(|n| n.membrane) {
            missing.push("membrane");
        }
        if !unit.externs.is_empty() {
            missing.push("extern");
        }
        ensure!(
            missing.is_empty(),
            "ABI v4 cannot link {}; generate a COFF object file first",
            missing.join(", ")
        );
        Some(strand)
    } else if output == Output::V5 {
        Some(strand_header(unit)?)
    } else {
        None
    };
    let mut flags = settings::builder();
    flags.enable("enable_probestack")?;
    flags.set("probestack_strategy", "inline")?;
    flags.set("opt_level", "speed")?;
    if output == Output::V5 && !unit.sources.is_empty() {
        // 断线时宿主顺着它往调用者找位置。
        flags.enable("preserve_frame_pointers")?;
    }
    let mut target = isa::lookup_by_name("x86_64-pc-windows-msvc")?;
    // 舍入指令必须在镜像内执行，不能让后端回退到 CRT 的 ceil / trunc 等。
    target.enable("sse41")?;
    let isa = target.finish(settings::Flags::new(flags))?;
    let mut module = ObjectModule::new(ObjectBuilder::new(isa, "strand", default_libcall_names())?);
    let mut symbols = Symbols {
        funcs: HashMap::new(),
        data: HashMap::new(),
        small: unit
            .funcs
            .iter()
            .filter(|f| lower::small(f))
            .map(|f| (f.name.as_str(), f))
            .collect(),
        pause: None,
        fails: RefCell::default(),
        output,
    };
    for d in &unit.data {
        let id = module.declare_anonymous_data(false, false)?;
        let mut desc = DataDescription::new();
        desc.define(
            if d.bytes.is_empty() {
                vec![0]
            } else {
                d.bytes.clone()
            }
            .into_boxed_slice(),
        );
        module.define_data(id, &desc)?;
        symbols.data.insert(&d.name, id);
    }
    for f in &unit.externs {
        if output == Output::V5 {
            ensure!(
                unit.version == x::Version::V0_2
                    || !matches!(
                        f.name.as_str(),
                        "native.text_utf8_ok"
                            | "native.text_decode_lossy"
                            | "native.date_offset_at"
                            | "native.random_system_seed"
                            | "native.hash_sha256"
                            | "native.hash_hmac_sha256"
                            | "native.text_is_letter"
                            | "native.text_is_digit"
                            | "native.text_is_space"
                            | "native.text_is_upper"
                            | "native.text_is_lower"
                            | "native.text_graphemes"
                            | "native.text_normalize"
                    ),
                "@{} needs XIR 0.2",
                f.name
            );
            symbols.funcs.insert(&f.name, v5::native(&mut module, f)?);
            continue;
        }
        let sig = signature(&module, &f.params, &f.rets);
        let id = module.declare_function(&format!("x_native.{}", f.name), Linkage::Import, &sig)?;
        symbols.funcs.insert(&f.name, id);
    }
    for f in &unit.funcs {
        let sig = signature(&module, &f.params, &f.rets);
        let id = module.declare_function(
            &format!("x_fn.{}", f.name),
            if output != Output::Object {
                Linkage::Local
            } else {
                Linkage::Export
            },
            &sig,
        )?;
        symbols.funcs.insert(&f.name, id);
    }
    let mut table = places::Table::default();
    for f in &unit.funcs {
        let id = symbols.funcs[f.name.as_str()];
        let mut places = Places::default();
        let mut ctx = module.make_context();
        ctx.func.signature = signature(&module, &f.params, &f.rets);
        let stops = output == Output::V5 && unit.version == x::Version::V0_2;
        let loops = if stops {
            lower::loops(f)
        } else {
            HashSet::new()
        };
        if symbols.pause.is_none() && !loops.is_empty() {
            symbols.pause = Some(v5::pause(&mut module)?);
        }
        lower::function(
            &mut module,
            &symbols,
            unit,
            f,
            &loops,
            &mut places,
            &mut ctx.func,
        )
        .with_context(|| format!("translating @{}", f.name))?;
        module
            .define_function(id, &mut ctx)
            .with_context(|| format!("generating machine code for @{}", f.name))?;
        table.add(id, &places, &ctx)?;
    }
    if let Some(strand) = image {
        let step = strand.weave.as_ref().context("missing `weave`")?;
        let activate = symbols.funcs[step.func.as_str()];
        let mut ext = (output == Output::V5)
            .then(|| v5::extension(unit, strand, &symbols, tool_doc))
            .transpose()?;
        if let Some(ext) = &mut ext {
            ext.rows.extend(table.row(unit)?);
        }
        entry(&mut module, unit, strand, step, activate, ext.as_ref())?;
    }
    Ok(module.finish().emit()?)
}

fn entry(
    module: &mut ObjectModule,
    unit: &x::Unit,
    strand: &x::Strand,
    step: &x::Step,
    activate: FuncId,
    ext: Option<&x_link::Extension>,
) -> Result<()> {
    // 直接复用 XIR 的规范字段文本，类型名或效应不能由后端重新拼写。
    let fields: Vec<_> = unit.ifaces.iter().map(x::Iface::abi_fields).collect();
    let tables: Vec<Vec<_>> = fields
        .iter()
        .map(|fs| {
            fs.iter()
                .map(|f| x_link::Field {
                    name: &f.name,
                    ty: &f.ty,
                    offset: f.offset,
                    size: f.size,
                })
                .collect()
        })
        .collect();
    let needs = strand
        .needs
        .iter()
        .filter(|n| !n.membrane)
        .map(|n| {
            let i = unit
                .ifaces
                .iter()
                .position(|iface| iface.name == n.target)
                .context("undeclared interface")?;
            Ok(x_link::Port {
                key: &n.key,
                optional: n.optional,
                interface: x_link::Interface {
                    name: &n.target,
                    major: n.major,
                    fields: &tables[i],
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let gives = strand
        .gives
        .iter()
        .map(|g| {
            let i = unit
                .ifaces
                .iter()
                .position(|f| f.name == g.iface)
                .context("the provided interface is not declared")?;
            Ok(x_link::Port {
                key: &g.key,
                optional: false,
                interface: x_link::Interface {
                    name: &g.iface,
                    major: g.major,
                    fields: &tables[i],
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let desc = x_link::Strand {
        name: &unit.name,
        needs: &needs,
        gives: &gives,
        frame_size: step.frame.size.try_into()?,
        frame_align: step.frame.align.try_into()?,
    }
    .define_image(module, activate, ext)?;
    let mut ctx = module.make_context();
    ctx.func.signature.returns.push(AbiParam::new(I64));
    let export =
        module.declare_function(x_link::entry_symbol(), Linkage::Export, &ctx.func.signature)?;
    let gv = module.declare_data_in_func(desc, &mut ctx.func);
    let mut fb = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb);
    let start = b.create_block();
    b.switch_to_block(start);
    let address = b.ins().global_value(I64, gv);
    b.ins().return_(&[address]);
    b.seal_all_blocks();
    b.finalize();
    module.define_function(export, &mut ctx)?;
    Ok(())
}
