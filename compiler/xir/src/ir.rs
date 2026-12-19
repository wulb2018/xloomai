//! XIR 的数据结构（spec/xir.md）。
//!
//! 名字（函数、数据、块、依赖键、成员、字段）一律按字符串保存，与文本格式一一对应；
//! 需要序号时用 [`Unit::need_index`]、[`Iface::member_index`] 等方法换算。

use std::fmt;

/// 源码位置（文本格式里的行、列，从 1 开始）。由程序直接构造的 XIR 没有位置，是 `(0, 0)`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

/// 机器类型（第 2 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MType {
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Ptr,
}

impl MType {
    pub const ALL: [MType; 7] = [MType::I8, MType::I16, MType::I32, MType::I64, MType::F32, MType::F64, MType::Ptr];

    pub fn name(self) -> &'static str {
        match self {
            MType::I8 => "i8",
            MType::I16 => "i16",
            MType::I32 => "i32",
            MType::I64 => "i64",
            MType::F32 => "f32",
            MType::F64 => "f64",
            MType::Ptr => "ptr",
        }
    }

    pub fn from_name(s: &str) -> Option<MType> {
        MType::ALL.into_iter().find(|t| t.name() == s)
    }

    pub fn is_int(self) -> bool {
        matches!(self, MType::I8 | MType::I16 | MType::I32 | MType::I64)
    }

    pub fn is_float(self) -> bool {
        matches!(self, MType::F32 | MType::F64)
    }

    /// 字节数。
    pub fn bytes(self) -> u32 {
        match self {
            MType::I8 => 1,
            MType::I16 => 2,
            MType::I32 | MType::F32 => 4,
            MType::I64 | MType::F64 | MType::Ptr => 8,
        }
    }
}

impl fmt::Display for MType {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// 一个 XIR 单元：一根线的镜像需要的全部内容（第 4 节），或者一个库单元（4.1）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Unit {
    /// 线的全名；库单元是模块的全名。
    pub name: String,
    /// 库单元：只有函数和它们用到的声明，没有线的头部，不能链接成镜像（4.1）。
    pub library: bool,
    pub types: Vec<TypeDecl>,
    pub ifaces: Vec<Iface>,
    pub membranes: Vec<Membrane>,
    pub data: Vec<Data>,
    pub externs: Vec<Extern>,
    /// 线的头部。库单元没有，其他单元必须有。
    pub strand: Option<Strand>,
    pub funcs: Vec<Func>,
}

impl Unit {
    pub fn func(&self, name: &str) -> Option<&Func> {
        self.funcs.iter().find(|f| f.name == name)
    }

    pub fn iface(&self, name: &str) -> Option<&Iface> {
        self.ifaces.iter().find(|i| i.name == name)
    }

    pub fn membrane(&self, name: &str) -> Option<&Membrane> {
        self.membranes.iter().find(|m| m.name == name)
    }

    pub fn type_decl(&self, name: &str) -> Option<&TypeDecl> {
        self.types.iter().find(|t| t.name == name)
    }

    /// `need` 的序号（6.1）。
    pub fn need_index(&self, key: &str) -> Option<usize> {
        self.strand.as_ref()?.needs.iter().position(|n| n.key == key)
    }

    pub fn give_index(&self, key: &str) -> Option<usize> {
        self.strand.as_ref()?.gives.iter().position(|g| g.key == key)
    }
}

// ---------------------------------------------------------------- 类型表

#[derive(Debug, Clone, PartialEq)]
pub struct TypeDecl {
    /// 规范类型文本（3.4），例如 `acme_canvas.Snapshot[acme_canvas.Gray8]`。
    pub name: String,
    pub kind: TypeKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeKind {
    Record { size: u64, align: u64, fields: Vec<FieldLayout> },
    Choice { size: u64, align: u64, variants: Vec<Variant> },
    Distinct { base: String },
}

/// 记录或分支里的一个字段：名字、规范类型文本、从值的开头算起的偏移。
#[derive(Debug, Clone, PartialEq)]
pub struct FieldLayout {
    pub name: String,
    pub ty: String,
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<FieldLayout>,
}

// ---------------------------------------------------------------- 接口与膜

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    Fn,
    Act,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Iface {
    /// 全名，例如 `acme_canvas.Canvas`。
    pub name: String,
    pub major: u32,
    pub members: Vec<IfaceMember>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IfaceMember {
    pub kind: MemberKind,
    pub name: String,
    /// 参数名和规范类型文本。
    pub params: Vec<(String, String)>,
    pub ret: String,
    pub pay: bool,
    pub fire: bool,
    pub commutes: bool,
    pub pos: Pos,
}

/// 接口 ABI 结构的一个字段（5.2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiField {
    pub name: String,
    pub ty: String,
    pub offset: usize,
    pub size: usize,
}

impl Iface {
    pub fn member(&self, name: &str) -> Option<&IfaceMember> {
        self.members.iter().find(|m| m.name == name)
    }

    pub fn member_index(&self, name: &str) -> Option<usize> {
        self.members.iter().position(|m| m.name == name)
    }

    /// 接口值的 ABI 结构（5.2）：`this`，然后每个 `fn` 成员一个字段、每个 `act` 成员两个字段。
    pub fn abi_fields(&self) -> Vec<AbiField> {
        let mut out = vec![("this".to_string(), "ptr".to_string())];
        for m in &self.members {
            let params = m.params.iter().map(|(n, t)| format!("{n}: {t}")).collect::<Vec<_>>().join(", ");
            match m.kind {
                MemberKind::Fn => {
                    let mut ty = format!("fn({params}) -> {}", m.ret);
                    match (m.pay, m.fire) {
                        (true, true) => ty.push_str(" uses pay, fire"),
                        (true, false) => ty.push_str(" uses pay"),
                        (false, true) => ty.push_str(" uses fire"),
                        (false, false) => {}
                    }
                    out.push((m.name.clone(), ty));
                }
                MemberKind::Act => {
                    let mut ty = format!("act({params}) -> {}", m.ret);
                    if m.commutes {
                        ty.push_str(" commutes");
                    }
                    out.push((m.name.clone(), ty));
                    let mut back: Vec<String> = m.params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                    if m.ret != "Unit" {
                        back.push(format!("result: {}", m.ret));
                    }
                    out.push((format!("{}.backward", m.name), format!("backward({})", back.join(", "))));
                }
            }
        }
        out.into_iter().enumerate().map(|(i, (name, ty))| AbiField { name, ty, offset: 8 * i, size: 8 }).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    WriteLayered,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Membrane {
    pub name: String,
    pub major: u32,
    /// `from shared "..."` 里的名字。
    pub source: String,
    pub fields: Vec<MembraneField>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MembraneField {
    pub name: String,
    pub ty: String,
    pub offset: u64,
    pub access: Access,
    pub pos: Pos,
}

impl Membrane {
    pub fn field(&self, name: &str) -> Option<&MembraneField> {
        self.fields.iter().find(|f| f.name == name)
    }

    pub fn field_index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }
}

// ---------------------------------------------------------------- 数据与外部函数

#[derive(Debug, Clone, PartialEq)]
pub struct Data {
    pub name: String,
    pub bytes: Vec<u8>,
    /// 写成字符串（而不是 `bytes "..."`）。只影响打印。
    pub text: bool,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Extern {
    pub name: String,
    pub params: Vec<MType>,
    pub rets: Vec<MType>,
    pub pos: Pos,
}

// ---------------------------------------------------------------- 线的头部

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Frame {
    pub size: u64,
    pub align: u64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Strand {
    pub name: String,
    pub version: u32,
    pub state: Frame,
    pub needs: Vec<Need>,
    pub gives: Vec<Give>,
    pub weave: Option<Step>,
    pub durings: Vec<During>,
    pub tools: Vec<Tool>,
    /// `act 键.成员`
    pub acts: Vec<KeyRef>,
    /// `write 键.字段`
    pub writes: Vec<KeyRef>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Need {
    pub key: String,
    /// 接口或膜的全名。
    pub target: String,
    pub major: u32,
    pub membrane: bool,
    pub optional: bool,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Give {
    pub key: String,
    pub iface: String,
    pub major: u32,
    pub pos: Pos,
}

/// 织入体：状态机函数和它的帧。
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub func: String,
    pub frame: Frame,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct During {
    /// 依赖键的路径，从外到内。
    pub path: Vec<String>,
    pub func: String,
    pub frame: Frame,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: String,
    pub params: Vec<(String, String)>,
    pub ret: String,
    pub imp: ToolImpl,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolImpl {
    Entry(String),
    Preview { draft: String, apply: String },
}

/// `键.名字`：依赖键加成员名或字段名。
#[derive(Debug, Clone, PartialEq)]
pub struct KeyRef {
    pub key: String,
    pub name: String,
    pub pos: Pos,
}

impl fmt::Display for KeyRef {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}", self.key, self.name)
    }
}

// ---------------------------------------------------------------- 函数

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FuncKind {
    #[default]
    Local,
    Entry,
    Step,
    Branch,
    Thunk,
}

impl FuncKind {
    pub fn name(self) -> &'static str {
        match self {
            FuncKind::Local => "local",
            FuncKind::Entry => "entry",
            FuncKind::Step => "step",
            FuncKind::Branch => "branch",
            FuncKind::Thunk => "thunk",
        }
    }

    /// 固定的签名（8.2，不含隐含参数）。`local` 没有固定签名。
    pub fn signature(self) -> Option<(&'static [MType], &'static [MType])> {
        use MType::*;
        match self {
            FuncKind::Local => None,
            FuncKind::Entry => Some((&[Ptr, Ptr, Ptr], &[I32])),
            FuncKind::Step => Some((&[Ptr], &[I32])),
            FuncKind::Branch => Some((&[Ptr, I64], &[I32])),
            FuncKind::Thunk => Some((&[Ptr], &[I32])),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Func {
    pub name: String,
    pub params: Vec<MType>,
    pub rets: Vec<MType>,
    pub kind: FuncKind,
    /// 第一个块是入口，它的参数就是函数的参数。
    pub blocks: Vec<Block>,
    pub pos: Pos,
}

impl Func {
    pub fn block(&self, name: &str) -> Option<&Block> {
        self.blocks.iter().find(|b| b.name == name)
    }
}

/// SSA 值，文本里写成 `v` 加数字。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Value(pub u32);

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "v{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub name: String,
    pub params: Vec<(Value, MType)>,
    pub insts: Vec<Inst>,
    pub term: Term,
    pub pos: Pos,
    /// 终结指令的位置。
    pub term_pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inst {
    pub results: Vec<Value>,
    pub op: Op,
    pub pos: Pos,
}

/// 指令（8.4）。
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Iconst { ty: MType, value: i128 },
    Fconst { ty: MType, value: f64 },
    Null,
    Data(String),
    Func(String),
    Slot { size: u64, align: u64 },
    Binary { op: BinaryOp, a: Value, b: Value },
    Unary { op: UnaryOp, a: Value },
    Convert { op: ConvertOp, to: MType, a: Value },
    Icmp { cond: IntCC, a: Value, b: Value },
    Fcmp { cond: FloatCC, a: Value, b: Value },
    Select { cond: Value, a: Value, b: Value },
    Load { ty: MType, ptr: Value, offset: i64 },
    Store { value: Value, ptr: Value, offset: i64 },
    Memcpy { dst: Value, src: Value, len: Value },
    Memset { dst: Value, byte: Value, len: Value },
    Memcmp { a: Value, b: Value, len: Value },
    Call { func: String, args: Vec<Value> },
    CallPtr { params: Vec<MType>, rets: Vec<MType>, callee: Value, args: Vec<Value> },
    Host(Host),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Iadd,
    Isub,
    Imul,
    IaddS,
    IsubS,
    ImulS,
    IaddU,
    IsubU,
    ImulU,
    Sdiv,
    Srem,
    Udiv,
    Urem,
    Band,
    Bor,
    Bxor,
    Ishl,
    Ushr,
    Sshr,
    Fadd,
    Fsub,
    Fmul,
    Fdiv,
    /// `ptr + i64`
    Padd,
    /// `ptr - ptr`，结果 `i64`
    Pdiff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    InegS,
    Bnot,
    Fneg,
    Fnearest,
    Ffloor,
    Fceil,
    Ftrunc,
    Fpromote,
    Fdemote,
    Ptoi,
    Itop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertOp {
    Sext,
    Uext,
    Itrunc,
    Stof,
    Utof,
    Ftos,
    Ftou,
    Bitcast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntCC {
    Eq,
    Ne,
    Slt,
    Sle,
    Sgt,
    Sge,
    Ult,
    Ule,
    Ugt,
    Uge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatCC {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// 宿主操作（第 7 节）。
#[derive(Debug, Clone, PartialEq)]
pub enum Host {
    State,
    OwnerStrand,
    OwnerCall,
    OwnerNew,
    OwnerFree { owner: Value },
    Alloc { owner: Value, size: Value, align: Value },
    Free { owner: Value, ptr: Value },
    Log { text: Value, len: Value },
    Report { text: Value, len: Value },
    Provide { key: String, value: Value },
    Call { target: KeyRef, args: Value, ret: Value },
    Act { target: KeyRef, args: Value, ret: Value },
    Undo { func: Value, env: Value },
    AfterQuiet { func: Value, env: Value },
    Trial,
    TrialOk { mark: Value },
    TrialUndo { mark: Value },
    Together { count: Value, limit: Value, func: Value, env: Value },
    Pay { tokens: Value, nanos: Value, func: Value, env: Value },
    Sleep { nanos: Value },
    Timer { nanos: Value },
    FieldRead { target: KeyRef, dst: Value },
    FieldWrite { target: KeyRef, src: Value },
}

impl Host {
    pub fn name(&self) -> &'static str {
        match self {
            Host::State => "host.state",
            Host::OwnerStrand => "host.owner_strand",
            Host::OwnerCall => "host.owner_call",
            Host::OwnerNew => "host.owner_new",
            Host::OwnerFree { .. } => "host.owner_free",
            Host::Alloc { .. } => "host.alloc",
            Host::Free { .. } => "host.free",
            Host::Log { .. } => "host.log",
            Host::Report { .. } => "host.report",
            Host::Provide { .. } => "host.provide",
            Host::Call { .. } => "host.call",
            Host::Act { .. } => "host.act",
            Host::Undo { .. } => "host.undo",
            Host::AfterQuiet { .. } => "host.after_quiet",
            Host::Trial => "host.trial",
            Host::TrialOk { .. } => "host.trial_ok",
            Host::TrialUndo { .. } => "host.trial_undo",
            Host::Together { .. } => "host.together",
            Host::Pay { .. } => "host.pay",
            Host::Sleep { .. } => "host.sleep",
            Host::Timer { .. } => "host.timer",
            Host::FieldRead { .. } => "host.field_read",
            Host::FieldWrite { .. } => "host.field_write",
        }
    }

    /// 值参数和它们应有的类型。
    pub fn operands(&self) -> Vec<(Value, MType)> {
        use MType::*;
        match self {
            Host::State | Host::OwnerStrand | Host::OwnerCall | Host::OwnerNew | Host::Trial => vec![],
            Host::OwnerFree { owner } => vec![(*owner, Ptr)],
            Host::Alloc { owner, size, align } => vec![(*owner, Ptr), (*size, I64), (*align, I64)],
            Host::Free { owner, ptr } => vec![(*owner, Ptr), (*ptr, Ptr)],
            Host::Log { text, len } | Host::Report { text, len } => vec![(*text, Ptr), (*len, I64)],
            Host::Provide { value, .. } => vec![(*value, Ptr)],
            Host::Call { args, ret, .. } | Host::Act { args, ret, .. } => vec![(*args, Ptr), (*ret, Ptr)],
            Host::Undo { func, env } | Host::AfterQuiet { func, env } => vec![(*func, Ptr), (*env, Ptr)],
            Host::TrialOk { mark } | Host::TrialUndo { mark } => vec![(*mark, I64)],
            Host::Together { count, limit, func, env } => vec![(*count, I64), (*limit, I64), (*func, Ptr), (*env, Ptr)],
            Host::Pay { tokens, nanos, func, env } => vec![(*tokens, I64), (*nanos, I64), (*func, Ptr), (*env, Ptr)],
            Host::Sleep { nanos } | Host::Timer { nanos } => vec![(*nanos, I64)],
            Host::FieldRead { dst, .. } => vec![(*dst, Ptr)],
            Host::FieldWrite { src, .. } => vec![(*src, Ptr)],
        }
    }

    /// 结果的类型。
    pub fn results(&self) -> &'static [MType] {
        use MType::*;
        match self {
            Host::State | Host::OwnerStrand | Host::OwnerCall | Host::OwnerNew | Host::Alloc { .. } => &[Ptr],
            Host::Call { .. } | Host::Act { .. } | Host::Pay { .. } | Host::Sleep { .. } => &[I32],
            Host::Trial | Host::Together { .. } => &[I64],
            _ => &[],
        }
    }

    /// 取消点（7.5）。
    pub fn is_cancel_point(&self) -> bool {
        matches!(self, Host::Call { .. } | Host::Act { .. } | Host::Together { .. } | Host::Pay { .. } | Host::Sleep { .. })
    }
}

/// 跳转目标：块名和传给块参数的值。
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub block: String,
    pub args: Vec<Value>,
}

/// 终结指令（8.5）。
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    Jump(Target),
    Brif { cond: Value, then: Target, other: Target },
    Switch { value: Value, default: Target, cases: Vec<(i128, Target)> },
    Return(Vec<Value>),
    Fail { text: Value, len: Value },
    Cancel,
}

impl Term {
    pub fn targets(&self) -> Vec<&Target> {
        match self {
            Term::Jump(t) => vec![t],
            Term::Brif { then, other, .. } => vec![then, other],
            Term::Switch { default, cases, .. } => std::iter::once(default).chain(cases.iter().map(|(_, t)| t)).collect(),
            Term::Return(_) | Term::Fail { .. } | Term::Cancel => vec![],
        }
    }
}
