//! 抽象语法树（spec/grammar.md 第 5、6 节）。

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ident {
    pub name: String,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    pub lines: Vec<String>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub uses: Vec<Use>,
    pub items: Vec<Item>,
    /// 写了 `reweave { replace ... }`：要读入 `std.upgrade`（types.md 8.6、8.7）。
    pub reweaves: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Use {
    pub path: Vec<Ident>,
    pub alias: Option<Ident>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub doc: Option<Doc>,
    pub public: bool,
    pub kind: ItemKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Strand(Strand),
    Interface(Interface),
    Record(Record),
    Choice(Choice),
    Distinct(Distinct),
    Membrane(Membrane),
    Fn(FnDecl),
    Act(ActDecl),
    Const(ConstDecl),
    Test(TestDecl),
}

/// `test "说明" { ... }`：只能写在 `_test.x` 文件的顶层。
#[derive(Debug, Clone, PartialEq)]
pub struct TestDecl {
    pub desc: String,
    pub body: Block,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Strand {
    pub name: Ident,
    pub version: u64,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub doc: Option<Doc>,
    pub kind: MemberKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MemberKind {
    Need(Need),
    Give(Give),
    Keep(Keep),
    Var(FieldVar),
    Const(ConstDecl),
    Weave(Block),
    During(During),
    Fn(FnDecl),
    Act(ActDecl),
    Tool(Tool),
    Migrate(Migrate),
}

#[derive(Debug, Clone, PartialEq)]
pub struct IfaceRef {
    pub path: Vec<Ident>,
    pub major: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Need {
    pub key: Ident,
    pub iface: IfaceRef,
    pub optional: bool,
    /// 可能对应几根线，用 `for` 挨个调用（types.md 9.6）。
    pub many: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Give {
    pub key: Ident,
    pub iface: IfaceRef,
    /// 是几根里的一根，只给写了 `many` 的 `need` 用（types.md 9.6）。
    pub many: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Keep {
    pub name: Ident,
    pub ty: Type,
    pub init: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldVar {
    pub name: Ident,
    pub ty: Type,
    pub init: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Migrate {
    /// 要迁移的 `keep` 的名字（types.md 9.5）。
    pub keep: Ident,
    /// 旧版本的类型：写在当前源码里的一个类型，结构要和旧版本的 `keep` 相同。
    pub from: Type,
    pub binding: Ident,
    pub body: Block,
}

#[derive(Debug, Clone, PartialEq)]
pub struct During {
    pub dep: Ident,
    pub body: Block,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Interface {
    pub name: Ident,
    pub version: u64,
    /// 写了 `remote`：能跨机器使用（remote.md）。
    pub remote: bool,
    /// 显式声明本地资源的取得、借用和关闭协议。
    pub resource: bool,
    pub members: Vec<IfaceMember>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IfaceMember {
    pub doc: Option<Doc>,
    pub sig: Sig,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sig {
    Fn(FnSig),
    Act(ActSig),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Pay,
    Fire,
    /// 会换掉自己这根线，或者别的线（`reweave { replace ... }`）。
    Reweave,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: Ident,
    pub ty: Type,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GenParam {
    pub name: Ident,
    pub bounds: Vec<Ident>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnSig {
    pub name: Ident,
    pub generics: Vec<GenParam>,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    pub uses: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActSig {
    pub name: Ident,
    pub generics: Vec<GenParam>,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    pub commutes: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    /// 方法的接收者，或类型上的函数所属的类型；普通函数为 `None`。
    pub owner: Option<FnOwner>,
    pub sig: FnSig,
    /// `native fn`：没有函数体，由标准库的原生部分实现（spec/std.md 第 1 节）。这时 `body` 是空块。
    pub native: bool,
    pub body: Block,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FnOwner {
    /// `fn (p: Point) dist(...)`；`mutable` 为 true 表示 `(var p: Point)`。
    Receiver { name: Ident, ty: Type, mutable: bool },
    /// `fn Point.origin()`
    Type(Ident),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActDecl {
    pub sig: ActSig,
    pub forward: Block,
    pub backward_arg: Option<Ident>,
    pub backward: Block,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: Ident,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    pub uses: Vec<Effect>,
    pub body: Block,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub name: Ident,
    pub generics: Vec<GenParam>,
    pub version: Option<u64>,
    pub fields: Vec<RecField>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecField {
    pub doc: Option<Doc>,
    pub private: Option<Pos>,
    pub name: Ident,
    pub ty: Type,
    pub default: Option<Expr>,
}

impl RecField {
    pub fn visible(&self, same_module: bool) -> bool {
        same_module || self.private.is_none()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub name: Ident,
    pub generics: Vec<GenParam>,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub doc: Option<Doc>,
    pub name: Ident,
    pub fields: Option<Vec<Param>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Distinct {
    pub name: Ident,
    pub ty: Type,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    WriteLayered,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Membrane {
    pub name: Ident,
    pub version: u64,
    pub source: String,
    pub fields: Vec<MemField>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemField {
    pub doc: Option<Doc>,
    pub name: Ident,
    pub ty: Type,
    pub offset: String,
    pub access: Access,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstDecl {
    pub name: Ident,
    pub ty: Option<Type>,
    pub value: Expr,
    pub else_: Option<ElseClause>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElseClause {
    pub binding: Option<Ident>,
    pub body: Block,
}

// ---------- 类型 ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Type {
    pub terms: Vec<TypeTerm>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeTerm {
    pub view: bool,
    pub path: Vec<Ident>,
    pub args: Vec<Type>,
    pub version: Option<u64>,
    pub refine: Option<Refine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefineKind {
    /// `in lo..hi`：数值范围。
    In,
    /// `len lo..hi`：长度范围。
    Len,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Refine {
    pub kind: RefineKind,
    pub lo: String,
    pub hi: String,
    pub inclusive: bool,
}

// ---------- 语句 ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub pos: Pos,
    /// 局部 `resource 名字 = ...`。只用于 Const 或带绑定的 Fire，检查后沿用其布局。
    pub resource: bool,
}

/// `if`、`while` 的条件。
#[derive(Debug, Clone, PartialEq)]
pub enum Cond {
    Expr(Expr),
    Bind { name: Ident, value: Expr },
}

impl Cond {
    pub fn value(&self) -> &Expr {
        match self {
            Self::Expr(e) | Self::Bind { value: e, .. } => e,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForLoop {
    pub label: Option<Ident>,
    /// 一个或两个名字；`_` 是 `None`。
    pub first: Option<Ident>,
    pub second: Option<Option<Ident>>,   // 写了第二个名字才是 `Some`
    pub iter: Expr,
    pub step: Option<Expr>,
    pub body: Block,
}

impl ForLoop {
    pub fn names(&self) -> impl Iterator<Item = &Ident> {
        self.first.iter().chain(self.second.iter().flatten())
    }
}

pub struct ForRange<'a> {
    pub op: BinOp,
    pub lo: &'a Expr,
    pub hi: &'a Expr,
    pub reversed: bool,
}

/// 只认范围本身或直接写在范围上的 reversed()，不改变普通方法调用的意义。
pub fn for_range(iter: &Expr) -> Option<ForRange<'_>> {
    fn inner(mut e: &Expr) -> &Expr {
        while let ExprKind::Paren(x) = &e.kind {
            e = x;
        }
        e
    }
    let (range, reversed) = match &inner(iter).kind {
        ExprKind::Call { callee, args } if args.is_empty() => {
            let ExprKind::Field { base, name } = &callee.kind else { return None };
            if name.name != "reversed" {
                return None;
            }
            (inner(base), true)
        }
        _ => (inner(iter), false),
    };
    let ExprKind::Binary { op: op @ (BinOp::Range | BinOp::RangeIncl), lhs, rhs } = &range.kind else { return None };
    Some(ForRange { op: *op, lo: lhs, hi: rhs, reversed })
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Const(ConstDecl),
    Unpack { pat: Pattern, value: Expr },
    Var { name: Ident, ty: Option<Type>, value: Expr },
    Set { place: Expr, value: Expr },
    /// `位置 <~ 值`：可撤销赋值。
    RevAssign { place: Expr, value: Expr },
    If { arms: Vec<(Cond, Block)>, else_: Option<Block> },
    For(Box<ForLoop>),
    While { label: Option<Ident>, cond: Cond, body: Block },
    Trial { body: Block, otherwise: Option<Block> },
    /// `hold` 块：块里等待时不交出执行权（concurrency.md 第 5 节）。
    Hold(Block),
    During(During),
    Return(Option<Expr>),
    Break(Option<Ident>),
    Continue(Option<Ident>),
    Require(Expr),
    /// `expect 条件`：只能写在 `test` 块里。
    Expect(Expr),
    Wait(Expr),
    Provide { key: Ident, value: Expr },
    /// `compensate` 为 `None` 表示写的是 `compensate none`。
    /// `bind`：`const 名字 = fire ...` 的名字（N1，types.md 8.1）。
    Fire { action: Expr, compensate: Option<Expr>, after_quiet: bool, bind: Option<Ident> },
    Draft(Block),
    Apply { binding: Ident, body: Block },
    Expr { expr: Expr, undo: Option<Expr> },
}

/// 装插件、拆插件（grammar.md 6.4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlugOp {
    /// `insert 路径`
    Insert,
    /// `retire 全名`
    Retire,
}

// ---------- 表达式 ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    /// `~a`：每一位都取反。
    BitNot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    And,
    Or,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Range,
    RangeIncl,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl BinOp {
    /// 源码里的写法。
    pub fn as_str(self) -> &'static str {
        match self {
            BinOp::And => "and",
            BinOp::Or => "or",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::Range => "..",
            BinOp::RangeIncl => "..=",
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
        }
    }

    /// 按位运算和移位。
    pub fn is_bit(self) -> bool {
        matches!(self, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StrSeg {
    Lit(String),
    Interp(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    pub name: Option<Ident>,
    pub value: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArmBody {
    Expr(Expr),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    pub pat: Pattern,
    /// `模式 if 条件 => ...`：条件不成立时接着看后面的分支。
    pub guard: Option<Expr>,
    pub body: ArmBody,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    Wild(Pos),
    Lit(Expr),
    /// 选择的分支或新绑定（由语义分析区分），可带子模式。
    Name { path: Vec<Ident>, args: Option<Vec<Pattern>> },
    /// `1..10`、`'a'..='z'`：整数或字符的一段。
    Range { lo: Expr, hi: Expr, incl: bool },
    /// `Point { x: 0, y, .. }`：只写字段名，就是把它绑定成同名的名字；没写全时要有 `..`。
    Record { ty: Vec<Ident>, fields: Vec<(Ident, Pattern)>, rest: bool },
    /// `[first, ..rest]`：`rest` 是 `..` 在第几项，和给中间那段起的名字。
    List { items: Vec<Pattern>, rest: Option<(usize, Option<Ident>)>, pos: Pos },
    /// `1 | 2`：几个里任意一个。
    Or(Vec<Pattern>),
}

impl Pattern {
    /// 报错时指的位置。
    pub fn pos(&self) -> Pos {
        match self {
            Pattern::Wild(p) | Pattern::List { pos: p, .. } => *p,
            Pattern::Lit(e) | Pattern::Range { lo: e, .. } => e.pos,
            Pattern::Name { path: ids, .. } | Pattern::Record { ty: ids, .. } => ids.first().expect("a name has at least one part").pos,
            Pattern::Or(ps) => ps.first().expect("there is at least one").pos(),
        }
    }

    /// 里面的各个模式（不算自己）。
    pub fn parts(&self) -> Vec<&Pattern> {
        match self {
            Pattern::Wild(_) | Pattern::Lit(_) | Pattern::Range { .. } => Vec::new(),
            Pattern::Name { args, .. } => args.iter().flatten().collect(),
            Pattern::Record { fields, .. } => fields.iter().map(|(_, p)| p).collect(),
            Pattern::List { items: ps, .. } | Pattern::Or(ps) => ps.iter().collect(),
        }
    }

    /// 自己直接写着的字面量。
    pub fn lits(&self) -> Vec<&Expr> {
        match self {
            Pattern::Lit(e) => vec![e],
            Pattern::Range { lo, hi, .. } => vec![lo, hi],
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(String),
    Float(String),
    Qty { num: String, unit: String },
    Str(Vec<StrSeg>),
    Char(char),
    Bool(bool),
    /// `()`：`Unit` 的值，例如 `ok(())`。
    Unit,
    SelfRef,
    Name(String),
    Paren(Box<Expr>),
    List(Vec<Expr>),
    Record { ty: Vec<Ident>, fields: Vec<(Ident, Expr)>, rest: Option<Box<Expr>> },
    Lambda { params: Vec<Ident>, body: Box<Expr> },
    Match { scrutinee: Box<Expr>, arms: Vec<Arm> },
    If { arms: Vec<(Cond, Expr)>, else_: Box<Expr> },
    Field { base: Box<Expr>, name: Ident },
    Call { callee: Box<Expr>, args: Vec<Arg> },
    /// `a[...]`：下标或类型参数，由语义分析区分。
    Index { base: Box<Expr>, args: Vec<Expr> },
    /// `e?` 或 `e ? "说明"`；说明是一个字符串表达式（可以含插值）。
    Try { inner: Box<Expr>, context: Option<Box<Expr>> },
    /// `wait 膜.字段 != 旧值 [within 时长]`：等字段变了，值是新读到的（types.md 9.3）。
    WaitField { field: Box<Expr>, old: Box<Expr>, within: Option<Box<Expr>> },
    /// `reweave { replace self with 路径 }`：值是 `Result[Unit, upgrade.Refused]`（types.md 8.6）。
    Reweave(Box<Expr>),
    /// `reweave { replace 键 with 路径 ... }`：依赖的键和路径，至少一项，键不重复（types.md 8.7）。值的类型同上，要等到换完。
    Replace(Vec<(Ident, Expr)>),
    /// `reweave { insert 路径 ... retire 全名 ... }`：至少一项（types.md 8.8）。值的类型同上，也要等到做完。
    Plug(Vec<(PlugOp, Expr)>),
    Unary { op: UnOp, operand: Box<Expr> },
    Binary { op: BinOp, lhs: Box<Expr>, rhs: Box<Expr> },
    Do(Box<Expr>),
    Pay { call: Box<Expr>, within: Vec<Expr> },
    /// `fire 调用 compensate 补救`，值是调用的结果。只出现在 `together` 的项里（grammar.md 6.7），别处的 `fire` 是语句。
    Fire { action: Box<Expr>, compensate: Option<Box<Expr>> },
    /// `together { a: 表达式 ... }`：各项同时进行，结果是按名字取值的记录。
    Together(Vec<(Ident, Expr)>),
    /// `together for x in 列表 [limit N] { 表达式 }`：结果是列表，顺序与原列表一致。
    TogetherFor { var: Ident, iter: Box<Expr>, limit: Option<Box<Expr>>, body: Box<Expr> },
    /// 测试里的 `weave 线名 [as 键]`：织入一根线，结果是它的句柄（testing.md 3.1）。
    /// 写了 `as` 时，它唯一的 `give` 对别的线来说叫这个名字。
    Weave { strand: Vec<Ident>, key: Option<Ident> },
}
