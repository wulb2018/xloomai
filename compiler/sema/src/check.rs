//! 类型与效应检查（spec/types.md）。
//!
//! 在名字解析之后进行，只检查没有名字错误的包。每个文件单独检查；用到别的文件、别的模块里的声明时，
//! 按声明所在文件的 `use` 和泛型参数去理解它的类型。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use x_syntax::ast::{self, *};
use x_syntax::{Diag, Fix};

use crate::builtin;
use crate::exhaust::{self, Kinds, Pat, Unit};
use crate::habits;
use crate::load::{FileId, ModId, World};
use crate::prelude;
use crate::resolve::{file_uses, suggest, Def, DefKind, ModTable};
use crate::ty::{is_prelude_err, prelude_err, union, FloatK, Infer, IntK, Ty, TypeId};
use crate::typed::{key, Callee, Key, PatRef, Ref, Typed};

mod resource;
mod size;

pub use size::{check_instances, Site};

const I64: Ty = Ty::Int(IntK::I64);

/// 函数、方法、可撤销操作、工具的签名。

const DRAFT_VALUE: &str = "这是一份草稿：内容写 `.value`，提交写 `.approve()`（testing.md 3.3）";
const MIGRATE_HINT: &str = "migrate 在新线织入之前执行，只能用 `old`、线的常量和模块里的函数（types.md 9.5）";

#[derive(Debug, Clone, Default)]
pub struct Signature {
    /// 用在诊断里的称呼，例如 "`send`"、"方法 `push`"。
    pub label: String,
    /// 泛型参数和约束。前 `outer` 个来自接收者的类型（`fn (s: Stack[T]) ...` 的 `T`）。
    pub generics: Vec<(String, Vec<String>)>,
    pub outer: usize,
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    pub act: bool,
    pub commutes: bool,
    pub pay: bool,
    pub fire: bool,
    pub reweave: bool,
    /// 方法声明的接收者类型。
    pub recv: Option<Ty>,
    pub recv_mut: bool,
    /// 内置方法对元素类型的要求，例如 `contains` 要求元素能判断相等。
    pub req: Vec<(Ty, &'static str)>,
}

/// 整个检查共用的信息。
pub struct Ctx<'w> {
    w: &'w World,
    tables: &'w [Option<ModTable>],
    uses: Vec<HashMap<String, ModId>>,
    /// 类型 → 方法名（含类型上的函数）→ (文件, 第几个声明)。
    methods: HashMap<TypeId, HashMap<String, (FileId, usize)>>,
    consts: RefCell<Consts>,
    /// 算过的类型大小（size.rs）。
    sizes: RefCell<size::Sizes>,
}

/// 模块和线的常量的类型：用到时才推断，常量由它的语法树节点指明。
#[derive(Default)]
struct Consts {
    done: HashMap<Key, Ty>,
    /// 正在推断的，后一个写在前一个的值里。
    doing: Vec<Key>,
    /// 值绕一圈又用到自己的。
    loops: HashSet<Key>,
    /// 把别的常量代进去以后有多少个式子（size.rs）。
    len: HashMap<Key, u64>,
    /// 代进去以后太长的；第一次超过上限的记下有多长，外面几层不记。
    long: HashMap<Key, Option<u64>>,
}

impl<'w> Ctx<'w> {
    pub fn new(w: &'w World, tables: &'w [Option<ModTable>]) -> Ctx<'w> {
        let uses = (0..w.files.len()).map(|f| file_uses(w, f)).collect();
        let mut methods: HashMap<TypeId, HashMap<String, (FileId, usize)>> = HashMap::new();
        for (m, t) in tables.iter().enumerate() {
            if t.is_none() {
                continue;
            }
            for &f in &w.modules[m].files {
                let Some(ast) = &w.files[f].ast else { continue };
                for (i, item) in ast.items.iter().enumerate() {
                    let ItemKind::Fn(fd) = &item.kind else { continue };
                    let tname = match &fd.owner {
                        Some(FnOwner::Receiver { ty, .. }) => ty.terms.first().and_then(|t| t.path.last()).map(|p| p.name.clone()),
                        Some(FnOwner::Type(id)) => Some(id.name.clone()),
                        None => None,
                    };
                    if let Some(name) = tname {
                        methods.entry(TypeId { m, name }).or_default().entry(fd.sig.name.name.clone()).or_insert((f, i));
                    }
                }
            }
        }
        Ctx { w, tables, uses, methods, consts: RefCell::default(), sizes: RefCell::default() }
    }

    fn def(&self, m: ModId, name: &str) -> Option<Def> {
        self.tables[m].as_ref()?.defs.get(name).copied()
    }

    fn item(&self, d: &Def) -> &'w ItemKind {
        &self.w.files[d.file].ast.as_ref().expect("有名字表的文件一定有语法树").items[d.item].kind
    }

    fn fn_at(&self, f: FileId, i: usize) -> Option<&'w FnDecl> {
        match &self.w.files[f].ast.as_ref()?.items[i].kind {
            ItemKind::Fn(fd) => Some(fd),
            _ => None,
        }
    }
}

/// 检查一个文件，返回它的诊断。
pub fn check_file(cx: &Ctx, f: FileId) -> Vec<Diag> {
    check_file_typed(cx, f).0
}

/// 检查一个文件，返回它的诊断和留给降级的结果（typed.rs）。
pub fn check_file_typed(cx: &Ctx, f: FileId) -> (Vec<Diag>, Typed) {
    let w = cx.w;
    let Some(ast) = &w.files[f].ast else { return (Vec::new(), Typed::default()) };
    let mut fx = Fx::blank(cx, f);
    for (i, item) in ast.items.iter().enumerate() {
        fx.owner = (f, i);
        fx.item(item);
    }
    fx.fit_open();
    fx.late_bounds();
    let inf = fx.inf;
    let mut typed = fx.typed;
    typed.map_types(&|t| inf.zonk(t).map(&|x| matches!(x, Ty::Var(_)).then_some(Ty::Unknown)));
    (fx.diags, typed)
}

// ---------------------------------------------------------------- 内部结构

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Fn,
    Tool,
    Draft,
    Apply,
    ActFwd,
    ActBwd,
    Weave,
    During,
    Test,
    Migrate,
    Init,
    Lambda,
}

#[derive(Clone)]
struct Body {
    kind: Kind,
    /// `return` 要交出的类型。
    ret: Ty,
    pay: bool,
    fire: bool,
    reweave: bool,
    /// 线的 fn / tool / act：把值存进线的字段要写 `copy`（types.md 7.1）。
    strand_code: bool,
    /// 返回 `Preview[T]` 的工具里的 `T`。
    preview: Option<Ty>,
}

impl Body {
    fn new(kind: Kind, ret: Ty) -> Body {
        Body { kind, ret, pay: false, fire: false, reweave: false, strand_code: false, preview: None }
    }
}

#[derive(Clone)]
struct Local {
    name: String,
    ty: Ty,
    mutable: bool,
    what: &'static str,
    /// 遍历 `many` 依赖的循环变量：依赖的键（types.md 9.6）。
    many: Option<String>,
}

/// 线里给句柄用的部分（testing.md 3.2）。
enum Part<'w> {
    Tool(FileId, &'w Tool),
    Give(FileId, &'w IfaceRef),
}

#[derive(Clone)]
enum Member<'w> {
    Need { ty: Ty, optional: bool, many: bool },
    Give(Ty),
    Keep(Ty),
    Var(Ty),
    Const(&'w ConstDecl),
    /// 线里的 fn / act / tool：成员的序号。
    Callable(usize),
}

#[derive(Clone)]
struct StrandCx<'w> {
    id: TypeId,
    ast: &'w Strand,
    members: HashMap<String, Member<'w>>,
}

/// 调用外面包着的效应关键字。
#[derive(Clone, Copy, Default)]
struct Wraps {
    do_: bool,
    undo: bool,
    pay: bool,
    fire: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Eff {
    Do,
    Pay,
    Fire,
    /// 换线：`reweave` 表达式，或者调用 `uses reweave` 的函数。
    Reweave,
    Rev,
}

#[derive(Clone, Copy, PartialEq)]
enum Ab {
    Eq,
    Order,
    Hash,
    /// 能编码成 JSON（agent.md 第 2 节）。
    Json,
}

enum Head {
    Generic(String),
    Def(ModId, Def),
    Prelude(String),
    Missing,
}

/// 名字或 `a.b` 链指的是什么。
enum PathK {
    Value,
    /// 模块里没有的名字，已经报过错。
    Opaque,
    Module(ModId),
    ModDef,
    Type(Head, String),
}

enum Target<'a> {
    Sig { sig: Signature, recv: Option<(Ty, &'a Expr)>, who: Callee },
    Prelude(String),
    Variant { id: TypeId, name: String, fields: Option<Vec<(String, Ty)>>, gens: Vec<String> },
    Distinct(TypeId),
    /// 出过错的调用：只检查参数本身。
    Loose,
}

/// 赋值或修改的目标最终落在哪里。
enum Root {
    Local { scope: usize, mutable: bool, what: &'static str, name: String },
    Member { name: String, mutable: bool, what: &'static str },
    Fixed { name: String, what: &'static str },
    Temp,
}

fn diag(code: &'static str, pos: Pos, msg: impl Into<String>) -> Diag {
    Diag::new(code, pos.line, pos.col, msg)
}

fn rename_fix(id: &Ident, to: &str) -> Fix {
    Fix { line: id.pos.line, col: id.pos.col, len: id.name.chars().count() as u32, replace: to.to_string() }
}

fn parse_int(s: &str) -> Option<i128> {
    let t: String = s.chars().filter(|c| *c != '_').collect();
    if let Some(h) = t.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()
    } else if let Some(b) = t.strip_prefix("0b") {
        i128::from_str_radix(b, 2).ok()
    } else if let Some(o) = t.strip_prefix("0o") {
        i128::from_str_radix(o, 8).ok()
    } else {
        t.parse().ok()
    }
}

/// `1.5s` 这样的量：数值乘以单位，得到纳秒数或 token 数，不足 1 的部分舍去。装不进 `I64` 时是 `None`。
pub fn qty(num: &str, unit: &str) -> Option<i64> {
    let factor: i128 = match unit {
        "us" => 1_000,
        "ms" => 1_000_000,
        "s" => 1_000_000_000,
        "min" => 60_000_000_000,
        "h" => 3_600_000_000_000,
        _ => 1,
    };
    let t: String = num.chars().filter(|c| *c != '_').collect();
    let (whole, part) = t.split_once('.').unwrap_or((&t, ""));
    // 小数点后面第 18 位以后的数，乘上最大的单位也不到 1 纳秒。
    let part = &part[..part.len().min(18)];
    let rest = part.parse::<i128>().unwrap_or(0) * factor / 10i128.pow(part.len() as u32);
    i64::try_from(whole.parse::<i128>().ok()?.checked_mul(factor)?.checked_add(rest)?).ok()
}

/// 限制里写的整数下限和上限（都含）。大到放不下的数按最大的算；不是整数时是 `None`。
fn whole_bounds(r: &Refine) -> Option<(i128, i128)> {
    let num = |s: &str| {
        let (neg, s) = s.strip_prefix('-').map_or((false, s), |x| (true, x));
        let whole = s.chars().all(|c| c.is_ascii_digit() || c == '_');
        let v = parse_int(s).or(whole.then_some(i128::MAX))?;
        Some(if neg { -v } else { v })
    };
    let (lo, hi) = (num(&r.lo)?, num(&r.hi)?);
    Some((lo, if r.inclusive { hi } else { hi.saturating_sub(1) }))
}

fn strip_paren(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren(x) => strip_paren(x),
        _ => e,
    }
}

/// 数字字面量（可以带负号）：它的类型跟着另一边走。
fn is_lit(e: &Expr) -> bool {
    match &strip_paren(e).kind {
        ExprKind::Int(_) | ExprKind::Float(_) => true,
        ExprKind::Unary { op: UnOp::Neg, operand } => is_lit(operand),
        _ => false,
    }
}

fn lit_default(e: &Expr) -> Ty {
    match &e.kind {
        ExprKind::Int(_) => I64,
        ExprKind::Float(_) => Ty::Float(FloatK::F64),
        ExprKind::Str(_) => Ty::Str,
        ExprKind::Char(_) => Ty::Char,
        ExprKind::Bool(_) => Ty::Bool,
        ExprKind::Qty { unit, .. } => {
            if unit == "tok" {
                Ty::Tokens
            } else {
                Ty::Duration
            }
        }
        ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => lit_default(operand),
        _ => Ty::Unknown,
    }
}

/// 模式里的整数、字符字面量的值。
fn lit_value(e: &Expr) -> Option<i128> {
    match &e.kind {
        ExprKind::Int(s) => parse_int(s),
        ExprKind::Char(c) => Some(*c as i128),
        ExprKind::Unary { operand, .. } => lit_value(operand).map(|v| -v),
        ExprKind::Paren(x) => lit_value(x),
        _ => None,
    }
}

fn lit_key(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Int(s) | ExprKind::Float(s) => s.clone(),
        ExprKind::Char(c) => format!("'{c}'"),
        ExprKind::Str(segs) => {
            let mut s = String::from("\"");
            for seg in segs {
                if let StrSeg::Lit(x) = seg {
                    s.push_str(x);
                }
            }
            s.push('"');
            s
        }
        ExprKind::Unary { operand, .. } => format!("-{}", lit_key(operand)),
        ExprKind::Paren(x) => lit_key(x),
        _ => "…".into(),
    }
}

fn path_of(e: &Expr) -> Option<Vec<Ident>> {
    match &e.kind {
        ExprKind::Name(n) => Some(vec![Ident { name: n.clone(), pos: e.pos }]),
        ExprKind::Field { base, name } => {
            let mut p = path_of(base)?;
            p.push(name.clone());
            Some(p)
        }
        _ => None,
    }
}

/// 把写在 `f[...]` 里的类型参数从表达式还原成类型。
fn expr_type(e: &Expr) -> Option<Type> {
    let (path, args) = match &e.kind {
        ExprKind::Index { base, args } => (path_of(base)?, args.iter().map(expr_type).collect::<Option<Vec<_>>>()?),
        _ => (path_of(e)?, Vec::new()),
    };
    Some(Type { terms: vec![TypeTerm { view: false, path, args, version: None, refine: None }], pos: e.pos })
}

fn is_copy_call(e: &Expr) -> bool {
    matches!(&strip_paren(e).kind, ExprKind::Call { callee, .. } if matches!(&callee.kind, ExprKind::Name(n) if n == "copy"))
}

fn lossless(from: &Ty, to: &Ty) -> bool {
    match (from, to) {
        (a, b) if a == b => true,
        (Ty::Int(a), Ty::Int(b)) => {
            if a.signed() {
                b.signed() && b.bits() > a.bits()
            } else {
                b.bits() > a.bits()
            }
        }
        (Ty::Int(a), Ty::Float(FloatK::F64)) => a.bits() <= 32,
        (Ty::Int(a), Ty::Float(FloatK::F32)) => a.bits() <= 16,
        (Ty::Float(FloatK::F32), Ty::Float(FloatK::F64)) => true,
        _ => false,
    }
}

/// 一个 `remote` 接口最多用到多少个自己定义的类型（remote.md 第 6 节，`x_xir::wire::MAX_TYPES`）。
const MAX_REMOTE_TYPES: usize = 256;

/// 类型里任何一层写了范围或长度限制。
fn has_refine(t: &Type) -> bool {
    t.terms.iter().any(|tt| tt.refine.is_some() || tt.args.iter().any(has_refine))
}

/// 膜字段的偏移：十进制或 `0x` / `0b`，可以带 `_`（grammar.md 2.5）。
fn offset_value(s: &str) -> Option<u64> {
    let t = s.replace('_', "");
    let (digits, radix) = match t.get(..2) {
        Some("0x") => (&t[2..], 16),
        Some("0b") => (&t[2..], 2),
        _ => (&t[..], 10),
    };
    u64::from_str_radix(digits, radix).ok()
}

struct Fx<'c, 'w> {
    cx: &'c Ctx<'w>,
    f: FileId,
    m: ModId,
    inf: Infer,
    scopes: Vec<Vec<Local>>,
    /// 只对含 resource 声明的最外层语句块做一次控制流检查。
    block_depth: usize,
    has_resources: bool,
    gens: Vec<(String, Vec<String>)>,
    strand: Option<StrandCx<'w>>,
    body: Body,
    loops: u32,
    during: Vec<String>,
    /// 正在检查 `together` 的某一项：进入时的作用域层数。
    together: Option<usize>,
    /// `compensate` / `undo` 后面的动作：本身就是要执行的效应，不再要求写 `fire` / `do`。
    implicit: bool,
    /// 在 `fire ... after quiet` 的动作里：这次调用结束以后才执行。
    quiet: bool,
    /// 当作 `x.成员`、`x.字段` 的左边使用的依赖名（表达式的 key），其他地方用到依赖名报 X0453。
    handles: HashSet<usize>,
    /// 在 `migrate` 的体里（包括里面的 lambda）：不能用线的成员（types.md 9.5，X0414）。
    migrating: bool,
    diags: Vec<Diag>,
    /// 调用时类型还没有推断出来的约束，整个文件检查完再查（`late_bounds`）。
    pending: Vec<Bound>,
    /// 正在检查第几个文件的第几个声明。
    owner: (FileId, usize),
    /// 当时还没有推断完的类型，和已经报过太大的类型（size.rs）。
    open: Vec<(Ty, Pos)>,
    big: HashSet<Ty>,
    /// 报过类型太长的声明。
    long: Option<(FileId, usize)>,
    /// 留给降级的结果。
    typed: Typed,
}

/// 一个等着检查的泛型约束。
struct Bound {
    ty: Ty,
    name: String,
    pos: Pos,
    label: String,
    /// 调用所在函数的泛型参数和它们的约束。
    gens: Vec<(String, Vec<String>)>,
}

/// 接收者类型的泛型参数，再加上函数自己的。名字相同的是同一个，函数只是给它加上要求：
/// `fn (s: Stack[T]) has[T: Eq](item: T)`（types.md 第 5 节）。
fn with_bounds(outer: &[String], own: &[GenParam]) -> Vec<(String, Vec<String>)> {
    let bounds = |g: &GenParam| g.bounds.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
    let mut out: Vec<(String, Vec<String>)> =
        outer.iter().map(|n| (n.clone(), own.iter().find(|g| g.name.name == *n).map(bounds).unwrap_or_default())).collect();
    out.extend(own.iter().filter(|g| !outer.contains(&g.name.name)).map(|g| (g.name.name.clone(), bounds(g))));
    out
}

/// 签名里的效应，用在诊断里。
fn uses_text(s: &Signature) -> String {
    let on: Vec<&str> = [(s.pay, "pay"), (s.fire, "fire"), (s.reweave, "reweave")].iter().filter(|(b, _)| *b).map(|(_, n)| *n).collect();
    if on.is_empty() {
        return "不写 uses".into();
    }
    format!("uses {}", on.join(", "))
}

impl<'c, 'w> Fx<'c, 'w> {
    fn blank(cx: &'c Ctx<'w>, f: FileId) -> Fx<'c, 'w> {
        Fx {
            cx,
            f,
            // 包里可以一个源文件都没有，`Query` 这时也要能建。
            m: cx.w.files.get(f).map_or(0, |x| x.module),
            inf: Infer::default(),
            scopes: vec![Vec::new()],
            block_depth: 0,
            has_resources: false,
            gens: Vec::new(),
            strand: None,
            body: Body::new(Kind::Init, Ty::Unknown),
            loops: 0,
            during: Vec::new(),
            together: None,
            implicit: false,
            quiet: false,
            handles: HashSet::new(),
            migrating: false,
            diags: Vec::new(),
            pending: Vec::new(),
            owner: (f, 0),
            open: Vec::new(),
            big: HashSet::new(),
            long: None,
            typed: Typed::default(),
        }
    }

    fn report(&mut self, d: Diag) {
        self.diags.push(d);
    }

    fn zonk(&self, t: &Ty) -> Ty {
        self.inf.zonk(t)
    }

    // ------------------------------------------------------------ 作用域

    fn push(&mut self) {
        self.scopes.push(Vec::new());
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn bind(&mut self, name: &str, ty: Ty, mutable: bool, what: &'static str) {
        self.scopes.last_mut().expect("至少有一层作用域").push(Local { name: name.to_string(), ty, mutable, what, many: None });
    }

    fn local(&self, n: &str) -> Option<(usize, &Local)> {
        for (i, sc) in self.scopes.iter().enumerate().rev() {
            if let Some(l) = sc.iter().rev().find(|l| l.name == n) {
                return Some((i, l));
            }
        }
        None
    }

    fn member(&self, n: &str) -> Option<Member<'w>> {
        self.strand.as_ref()?.members.get(n).cloned()
    }

    fn gen_names(&self) -> Vec<String> {
        self.gens.iter().map(|(n, _)| n.clone()).collect()
    }

    // ------------------------------------------------------------ 类型的写法 → 类型

    fn head(&self, file: FileId, path: &[Ident], gens: &[String]) -> Head {
        let m = self.cx.w.files[file].module;
        match path {
            [one] => {
                let n = &one.name;
                if gens.contains(n) {
                    return Head::Generic(n.clone());
                }
                if let Some(d) = self.cx.def(m, n) {
                    if d.kind.is_type() {
                        return Head::Def(m, d);
                    }
                }
                if prelude::is_type(n) {
                    return Head::Prelude(n.clone());
                }
                Head::Missing
            }
            [a, b] => match self.cx.uses[file].get(&a.name) {
                Some(m2) => match self.cx.def(*m2, &b.name) {
                    Some(d) if d.kind.is_type() => Head::Def(*m2, d),
                    _ => Head::Missing,
                },
                None => Head::Missing,
            },
            _ => Head::Missing,
        }
    }

    /// 在文件 `file` 里理解类型 `t`。`report` 为 false 时不报错（别处的声明在它自己的文件里检查）。
    fn conv(&mut self, file: FileId, t: &Type, gens: &[String], report: bool) -> Ty {
        if t.terms.len() > 1 {
            if report {
                self.report(
                    diag("X0325", t.pos, "`|` 只能写在 Result 的错误部分").hint("例如 `Result[Config, ReadErr | ParseErr]`"),
                );
            }
            return Ty::Unknown;
        }
        self.term(file, &t.terms[0], gens, report, t.pos)
    }

    fn conv_err(&mut self, file: FileId, t: &Type, gens: &[String], report: bool) -> Ty {
        let mut xs = Vec::new();
        for tt in &t.terms {
            xs.push(self.term(file, tt, gens, report, t.pos));
        }
        union(xs)
    }

    fn arity_err(&mut self, report: bool, pos: Pos, shown: &str, want: usize, got: usize) {
        if !report {
            return;
        }
        let msg = if want == 0 {
            format!("`{shown}` 不带类型参数")
        } else {
            format!("`{shown}` 要 {want} 个类型参数，这里写了 {got} 个")
        };
        self.report(diag("X0325", pos, msg));
    }

    fn term(&mut self, file: FileId, tt: &TypeTerm, gens: &[String], report: bool, pos: Pos) -> Ty {
        let t = self.bare_term(file, tt, gens, report, pos);
        if let (true, Some(r)) = (report, &tt.refine) {
            self.refine(&t, r, tt.path.first().map_or(pos, |p| p.pos));
        }
        if report {
            return self.fit_written(t, tt.path.first().map_or(pos, |p| p.pos));
        }
        t
    }

    /// 写在类型 `t` 后面的限制（types.md 1.3）：种类要对得上，边界要写对，至少要有一个值满足它（X0328）。
    fn refine(&mut self, t: &Ty, r: &Refine, pos: Pos) {
        let mut base = t.clone();
        while let Ty::Adt(id, _) = &base {
            match self.distinct_base(id) {
                Some(b) if b != base => base = b,
                _ => break,
            }
        }
        let shown = format!("{} {}{}{}", if r.kind == RefineKind::In { "in" } else { "len" }, r.lo, if r.inclusive { "..=" } else { ".." }, r.hi);
        let (msg, hint) = match (&base, r.kind) {
            (Ty::Unknown | Ty::Param(_), _) => return,
            (Ty::Int(k), RefineKind::In) => match whole_bounds(r) {
                None => (format!("`{t} {shown}` 的边界不是整数"), "整数类型的范围两头都写整数"),
                Some((lo, hi)) => {
                    let (min, max) = k.range();
                    if lo.max(min) <= hi.min(max) {
                        return;
                    }
                    (format!("`{t} {shown}` 里一个数也没有"), "小的写在前面，并且要在这个类型装得下的数里面")
                }
            },
            (Ty::Float(_), RefineKind::In) => {
                let num = |s: &str| s.replace('_', "").parse::<f64>().ok();
                match (num(&r.lo), num(&r.hi)) {
                    (Some(lo), Some(hi)) if lo < hi || lo == hi && r.inclusive => return,
                    (Some(_), Some(_)) => (format!("`{t} {shown}` 里一个数也没有"), "小的写在前面"),
                    _ => (format!("`{t} {shown}` 的边界要写成十进制的数"), "例如 `F64 in 0.5..=2.5`"),
                }
            }
            (Ty::Str | Ty::Bytes | Ty::List(_), RefineKind::Len) => match whole_bounds(r) {
                None => (format!("`{t} {shown}` 的边界不是整数"), "长度两头都写整数"),
                Some((lo, hi)) if lo.max(0) <= hi => return,
                Some(_) => (format!("`{t} {shown}` 里一个长度也没有"), "小的写在前面，长度不会是负数"),
            },
            (_, RefineKind::In) => (format!("{t} 后面不能写 `{shown}`"), "`in` 只能写在整数和小数后面；限制 String、Bytes、List 的长度写 `len`"),
            (_, RefineKind::Len) => (format!("{t} 后面不能写 `{shown}`"), "`len` 只能写在 String、Bytes、List 后面；限制数的大小写 `in`"),
        };
        self.report(diag("X0328", pos, msg).hint(hint));
    }

    fn bare_term(&mut self, file: FileId, tt: &TypeTerm, gens: &[String], report: bool, pos: Pos) -> Ty {
        let shown = tt.path.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(".");
        let pos = tt.path.first().map(|p| p.pos).unwrap_or(pos);
        match self.head(file, &tt.path, gens) {
            Head::Generic(n) => {
                if !tt.args.is_empty() {
                    self.arity_err(report, pos, &shown, 0, tt.args.len());
                }
                Ty::Param(n)
            }
            Head::Prelude(n) => {
                let scalar = match n.as_str() {
                    "Bool" => Some(Ty::Bool),
                    "Char" => Some(Ty::Char),
                    "String" => Some(Ty::Str),
                    "Bytes" => Some(Ty::Bytes),
                    "Unit" => Some(Ty::Unit),
                    "Duration" => Some(Ty::Duration),
                    "Tokens" => Some(Ty::Tokens),
                    "RangeErr" => Some(Ty::RangeErr),
                    "OverBudget" => Some(Ty::OverBudget),
                    "F32" => Some(Ty::Float(FloatK::F32)),
                    "F64" => Some(Ty::Float(FloatK::F64)),
                    s => IntK::from_name(s).map(Ty::Int),
                };
                if let Some(t) = scalar {
                    if !tt.args.is_empty() {
                        self.arity_err(report, pos, &shown, 0, tt.args.len());
                    }
                    return t;
                }
                let want = if matches!(n.as_str(), "Map" | "Result") { 2 } else { 1 };
                if tt.args.len() != want {
                    self.arity_err(report, pos, &shown, want, tt.args.len());
                    return Ty::Unknown;
                }
                let a0 = self.conv(file, &tt.args[0], gens, report);
                match n.as_str() {
                    "List" => Ty::list(a0),
                    "Option" => Ty::opt(a0),
                    "Preview" => Ty::Preview(Box::new(a0)),
                    "Map" => {
                        let v = self.conv(file, &tt.args[1], gens, report);
                        if report && !self.has(&a0, Ab::Hash) {
                            let a = self.zonk(&a0);
                            self.report(
                                diag("X0360", tt.args[0].pos, format!("Map 的键 {a} 不能哈希"))
                                    .hint("键可以是整数、Bool、Char、String、Bytes，或者只含这些的记录、选择；泛型参数要写 [K: Hash]"),
                            );
                        }
                        Ty::Map(Box::new(a0), Box::new(v))
                    }
                    "Result" => {
                        let e = self.conv_err(file, &tt.args[1], gens, report);
                        Ty::res(a0, e)
                    }
                    _ => Ty::Unknown,
                }
            }
            Head::Def(m, d) => {
                let id = TypeId { m, name: tt.path.last().expect("类型路径至少有一段").name.clone() };
                if d.kind == DefKind::Distinct && id.name == "Handle" && self.cx.w.std_mods.get("testing") == Some(&m) {
                    return Ty::Handle(TypeId { m, name: String::new() });
                }
                if d.kind == DefKind::Strand && self.cx.w.files[file].test && tt.args.is_empty() {
                    return Ty::Handle(id);
                }
                match d.kind {
                    DefKind::Record | DefKind::Choice | DefKind::Distinct => {
                        let want = self.adt_generics(&id).len();
                        if tt.args.len() != want {
                            self.arity_err(report, pos, &shown, want, tt.args.len());
                            return Ty::Adt(id, vec![Ty::Unknown; want]);
                        }
                        let mut args = Vec::new();
                        for a in &tt.args {
                            args.push(self.conv(file, a, gens, report));
                        }
                        Ty::Adt(id, args)
                    }
                    k => {
                        if report {
                            self.report(
                                diag("X0325", pos, format!("`{shown}` 是{}，只能写在 need / give 后面", k.label()))
                                    .hint("线之间通过 need 拿到依赖，不能把接口、膜或线当作参数、字段的类型"),
                            );
                        }
                        Ty::Unknown
                    }
                }
            }
            Head::Missing => Ty::Unknown,
        }
    }

    fn iface_ty(&self, r: &IfaceRef) -> Ty {
        match self.head(self.f, &r.path, &[]) {
            Head::Def(m, d) => {
                let id = TypeId { m, name: r.path.last().expect("接口路径至少有一段").name.clone() };
                match d.kind {
                    DefKind::Interface => Ty::Iface(id),
                    DefKind::Membrane => Ty::Membrane(id),
                    _ => Ty::Unknown,
                }
            }
            _ => Ty::Unknown,
        }
    }

    // ------------------------------------------------------------ 自己定义的类型

    fn adt_kind(&self, id: &TypeId) -> Option<DefKind> {
        self.cx.def(id.m, &id.name).map(|d| d.kind)
    }

    fn adt_generics(&self, id: &TypeId) -> Vec<String> {
        let Some(d) = self.cx.def(id.m, &id.name) else { return Vec::new() };
        let gs = match self.cx.item(&d) {
            ItemKind::Record(r) => &r.generics,
            ItemKind::Choice(c) => &c.generics,
            _ => return Vec::new(),
        };
        gs.iter().map(|g| g.name.name.clone()).collect()
    }

    fn gen_map(gens: &[String], args: &[Ty]) -> HashMap<String, Ty> {
        gens.iter().enumerate().map(|(i, g)| (g.clone(), args.get(i).cloned().unwrap_or(Ty::Unknown))).collect()
    }

    fn record_fields(&mut self, id: &TypeId, args: &[Ty]) -> Option<Vec<(String, Ty)>> {
        let d = self.cx.def(id.m, &id.name)?;
        let ItemKind::Record(r) = self.cx.item(&d) else { return None };
        let gens: Vec<String> = r.generics.iter().map(|g| g.name.name.clone()).collect();
        let map = Self::gen_map(&gens, args);
        let mut out = Vec::new();
        for fl in &r.fields {
            let t = self.conv(d.file, &fl.ty, &gens, false).subst(&map);
            out.push((fl.name.name.clone(), t));
        }
        Some(out)
    }

    #[allow(clippy::type_complexity)]
    fn variants(&mut self, id: &TypeId, args: &[Ty]) -> Option<Vec<(String, Option<Vec<(String, Ty)>>)>> {
        let d = self.cx.def(id.m, &id.name)?;
        let ItemKind::Choice(c) = self.cx.item(&d) else { return None };
        let gens: Vec<String> = c.generics.iter().map(|g| g.name.name.clone()).collect();
        let map = Self::gen_map(&gens, args);
        let mut out = Vec::new();
        for v in &c.variants {
            let fields = match &v.fields {
                Some(ps) => {
                    let mut fs = Vec::new();
                    for p in ps {
                        fs.push((p.name.name.clone(), self.conv(d.file, &p.ty, &gens, false).subst(&map)));
                    }
                    Some(fs)
                }
                None => None,
            };
            out.push((v.name.name.clone(), fields));
        }
        Some(out)
    }

    fn distinct_base(&mut self, id: &TypeId) -> Option<Ty> {
        let d = self.cx.def(id.m, &id.name)?;
        let ItemKind::Distinct(x) = self.cx.item(&d) else { return None };
        Some(self.conv(d.file, &x.ty, &[], false))
    }

    /// 这个类型的值会不会编码成 JSON 的 `null`（agent.md 第 2 节）：`Unit`、`RangeErr`、`OverBudget`、`Option`，
    /// 以及底层是它们的区分类型。
    /// 泛型参数的实际类型不知道，也算；`std.json` 的 `Value` 可以是 `null`。
    fn json_null(&mut self, t: &Ty) -> bool {
        match t {
            Ty::Unit | Ty::RangeErr | Ty::OverBudget | Ty::Opt(_) | Ty::Param(_) => true,
            Ty::Adt(id, _) if self.is_json_value(id) => true,
            Ty::Adt(id, _) if self.adt_kind(id) == Some(DefKind::Distinct) => match self.distinct_base(id) {
                Some(b) if b != *t => self.json_null(&b),
                _ => false,
            },
            _ => false,
        }
    }

    /// `std.json` 的 `Value`：编码成它表示的 JSON 本身，不按选择的规则写分支名（std.md 第 9 节）。
    fn is_json_value(&self, id: &TypeId) -> bool {
        id.name == "Value" && self.cx.w.std_mods.get("json") == Some(&id.m)
    }

    /// 工具的参数和结果，以及 `Json` 约束的类型，要能编码成 JSON（agent.md 第 2 节）。不能时返回原因。`seen`：已经看过的类型，
    /// 递归的类型只看一遍。
    fn json_bad(&mut self, t: &Ty, seen: &mut Vec<Ty>) -> Option<String> {
        match t {
            Ty::Param(n) => {
                let ok = self.gens.iter().any(|(g, bs)| g == n && bs.iter().any(|b| b == "Json"));
                (!ok).then(|| format!("泛型参数 `{n}` 没有 Json 约束"))
            }
            Ty::Range(_) | Ty::Handle(_) => Some(format!("`{t}` 不是能保存的值")),
            Ty::Iface(_) => Some(format!("`{t}` 是接口")),
            Ty::Membrane(_) => Some(format!("`{t}` 是膜")),
            Ty::Strand(_) => Some(format!("`{t}` 是线")),
            Ty::Func(..) => Some("函数不能编码".into()),
            Ty::Opt(x) if self.json_null(x) => Some(format!("`{t}` 的 none 和里面的值都编码成 null，分不清")),
            Ty::List(x) | Ty::Opt(x) | Ty::Preview(x) => self.json_bad(x, seen),
            Ty::Map(k, v) | Ty::Res(k, v) => {
                let (k, v) = (k.clone(), v.clone());
                self.json_bad(&k, seen).or_else(|| self.json_bad(&v, seen))
            }
            Ty::Union(ms) => ms.clone().iter().find_map(|m| self.json_bad(m, seen)),
            Ty::Adt(id, args) => {
                // 显示名省略模块，不能拿来区分同名类型或泛型实参。
                if seen.contains(t) {
                    return None;
                }
                seen.push(t.clone());
                let inner: Vec<Ty> = match self.adt_kind(id) {
                    Some(DefKind::Record) => self.record_fields(id, args).unwrap_or_default().into_iter().map(|(_, x)| x).collect(),
                    Some(DefKind::Choice) => self.variants(id, args).unwrap_or_default().into_iter().flat_map(|(_, fs)| fs.unwrap_or_default()).map(|(_, x)| x).collect(),
                    Some(DefKind::Distinct) => self.distinct_base(id).into_iter().collect(),
                    _ => Vec::new(),
                };
                inner.iter().find_map(|x| self.json_bad(x, seen)).map(|why| format!("`{t}` 里{}{why}", if why.starts_with('`') { " " } else { "" }))
            }
            _ => None,
        }
    }

    /// `t` 的值里面是不是直接放着一个 `id` 的值。`List`、`Map` 的内容放在别处，不算。
    fn holds(&mut self, t: &Ty, id: &TypeId, seen: &mut Vec<Ty>) -> bool {
        let inner: Vec<Ty> = match t {
            Ty::Opt(x) | Ty::Preview(x) => vec![(**x).clone()],
            Ty::Res(a, b) => vec![(**a).clone(), (**b).clone()],
            Ty::Union(ms) => ms.clone(),
            Ty::Adt(i, _) if i == id => return true,
            Ty::Adt(i, args) => {
                // 泛型每一层都换一种参数时没有尽头；这种类型在检查它自己的时候会报错。
                if seen.len() > 100 || seen.contains(t) {
                    return false;
                }
                seen.push(t.clone());
                match self.adt_kind(i) {
                    Some(DefKind::Record) => self.record_fields(i, args).unwrap_or_default().into_iter().map(|(_, x)| x).collect(),
                    Some(DefKind::Choice) => self.variants(i, args).unwrap_or_default().into_iter().flat_map(|(_, fs)| fs.unwrap_or_default()).map(|(_, x)| x).collect(),
                    Some(DefKind::Distinct) => self.distinct_base(i).into_iter().collect(),
                    _ => Vec::new(),
                }
            }
            _ => return false,
        };
        inner.iter().any(|x| self.holds(x, id, seen))
    }

    /// 记录、选择的一个字段，或者区分类型的底层类型，直接放着正在声明的类型自己：这样的值没有尽头。报了错返回真。
    fn endless(&mut self, name: &Ident, part: Option<&Ident>, t: &Ty, pos: Pos) -> bool {
        let id = TypeId { m: self.m, name: name.name.clone() };
        if !self.holds(t, &id, &mut Vec::new()) {
            return false;
        }
        let what = part.map_or("它".to_string(), |p| format!(" `{}` ", p.name));
        self.report(
            diag("X0326", pos, format!("`{}` 里面又放着一个 `{}`，这样的值没有尽头", name.name, name.name))
                .hint(format!("把{what}换成列表，例如 `List[{}]`：没有的时候是空列表，有一个时就放一项", name.name)),
        );
        true
    }

    /// 工具的参数和结果：在 [`Self::json_bad`] 之外，还不能含 `std.json` 的 `Value`。宿主按类型表编码，不认识它（agent.md 第 2 节）。
    fn tool_json_bad(&mut self, t: &Ty) -> Option<String> {
        let mut seen = Vec::new();
        if let Some(why) = self.json_bad(t, &mut seen) {
            return Some(why);
        }
        seen.iter().any(|ty| matches!(ty, Ty::Adt(id, _) if self.is_json_value(id)))
            .then(|| "宿主还不认识 `json.Value`".into())
    }

    /// 接口的成员：不能带泛型参数；写了 `remote` 时，成员和类型要能跨机器（remote.md 第 2 节）。
    fn iface_decl(&mut self, i: &'w Interface) {
        if i.resource {
            self.resource_protocol(i);
        }
        let mut used: Vec<Ty> = Vec::new();
        for im in &i.members {
            let (name, generics, params, ret) = match &im.sig {
                ast::Sig::Fn(s) => (&s.name, &s.generics, &s.params, &s.ret),
                ast::Sig::Act(a) => (&a.name, &a.generics, &a.params, &a.ret),
            };
            if let Some(g) = generics.first() {
                self.report(
                    diag("X0454", g.name.pos, format!("接口的成员 `{}` 不能带泛型参数", name.name))
                        .hint("接口两边的线分开编译，不知道对方会用哪些类型；写成具体的类型，或者给每种类型写一个成员"),
                );
                continue;
            }
            if let ast::Sig::Fn(s) = &im.sig {
                if s.uses.contains(&Effect::Reweave) {
                    self.report(
                        diag("X0443", name.pos, format!("接口 `{}` 的成员 `{}` 不能写 uses reweave", i.name.name, name.name))
                            .hint("换掉自己只能由线自己的工具发起；别的线要触发时，让它的使用者调用那个工具"),
                    );
                    continue;
                }
            }
            if !i.remote {
                continue;
            }
            let bad = match &im.sig {
                ast::Sig::Act(_) => Some(("是 act：对方断开时撤销做不完", "写成 fn；需要撤销时，另写一个取消用的 fn，由调用方在 `undo` 里调用")),
                ast::Sig::Fn(s) if s.uses.contains(&Effect::Pay) => Some(("写了 uses pay：预算只在本机有效", "去掉 uses pay，由提供方自己控制花费")),
                _ => None,
            };
            if let Some((why, hint)) = bad {
                self.report(diag("X0490", name.pos, format!("remote 接口 `{}` 的成员 `{}` {why}", i.name.name, name.name)).hint(hint));
                continue;
            }
            // 参数最外层的限制由提供方的入口检查，别处的限制没有人检查。
            let inner = |t: &Type| t.terms.iter().flat_map(|tt| &tt.args).any(has_refine);
            let tys = params.iter().map(|p| (&p.ty, format!("参数 `{}` ", p.name.name), inner(&p.ty))).chain(ret.iter().map(|r| (r, "结果".to_string(), has_refine(r))));
            for (ty, what, refined) in tys {
                let t = self.conv(self.f, ty, &[], false);
                let problem = if refined { Some(("X0492", "带范围或长度限制".to_string())) } else { self.wire_bad(&t, &mut Vec::new(), &mut used) };
                let Some((code, why)) = problem else { continue };
                let hint = if code == "X0492" {
                    "限制只能写在参数的最外层，由提供方的入口检查；里面的值在函数里检查，不合格时返回错误（remote.md 第 2 节）"
                } else {
                    "Preview 是工具交给模型看的草稿，只在本机有意义；直接写里面的类型（remote.md 第 2 节）"
                };
                self.report(diag(code, ty.pos, format!("remote 接口 `{}` 的成员 `{}` 的{what}不能跨机器：{why}", i.name.name, name.name)).hint(hint));
            }
        }
        if used.len() > MAX_REMOTE_TYPES {
            self.report(
                diag("X0491", i.name.pos, format!("remote 接口 `{}` 用到了 {} 个自己定义的类型，最多 {MAX_REMOTE_TYPES} 个", i.name.name, used.len()))
                    .hint("把接口拆成几个"),
            );
        }
    }

    /// 类型 `t` 不能跨机器时，给出诊断码和原因。接口、膜、线本来就不能写成参数的类型（X0325）。`seen` 是这次已经看过的类型，`used` 收集用到的自己定义的类型。
    fn wire_bad(&mut self, t: &Ty, seen: &mut Vec<Ty>, used: &mut Vec<Ty>) -> Option<(&'static str, String)> {
        match t {
            Ty::Preview(_) => Some(("X0491", format!("`{t}` 是工具的草稿"))),
            Ty::List(x) | Ty::Opt(x) => self.wire_bad(x, seen, used),
            Ty::Map(k, v) | Ty::Res(k, v) => self.wire_bad(k, seen, used).or_else(|| self.wire_bad(v, seen, used)),
            Ty::Union(ms) => ms.iter().find_map(|m| self.wire_bad(m, seen, used)),
            Ty::Adt(id, args) => {
                if seen.contains(t) {
                    return None;
                }
                seen.push(t.clone());
                if !used.contains(t) {
                    used.push(t.clone());
                }
                let d = self.cx.def(id.m, &id.name)?;
                let limited = match self.cx.item(&d) {
                    ItemKind::Record(r) => r.fields.iter().find(|f| has_refine(&f.ty)).map(|f| format!("字段 `{}` ", f.name.name)),
                    ItemKind::Choice(c) => c
                        .variants
                        .iter()
                        .find_map(|v| v.fields.iter().flatten().find(|p| has_refine(&p.ty)).map(|p| format!("分支 `{}` 的字段 `{}` ", v.name.name, p.name.name))),
                    ItemKind::Distinct(x) if has_refine(&x.ty) => Some("底层类型".into()),
                    _ => None,
                };
                if let Some(at) = limited {
                    return Some(("X0492", format!("`{t}` 的{at}带范围或长度限制")));
                }
                let inner: Vec<Ty> = match d.kind {
                    DefKind::Record => self.record_fields(id, args).unwrap_or_default().into_iter().map(|(_, x)| x).collect(),
                    DefKind::Choice => self.variants(id, args).unwrap_or_default().into_iter().flat_map(|(_, fs)| fs.unwrap_or_default()).map(|(_, x)| x).collect(),
                    DefKind::Distinct => self.distinct_base(id).into_iter().collect(),
                    _ => Vec::new(),
                };
                inner.iter().find_map(|x| self.wire_bad(x, seen, used)).map(|(c, why)| (c, format!("`{t}` 里的 {why}")))
            }
            _ => None,
        }
    }

    /// 膜的字段（types.md 9.3）：类型能放进共享内存，偏移按类型对齐，字段之间不重叠。
    fn membrane_decl(&mut self, mb: &'w Membrane) {
        let hint = "膜的字段只能是 Bool、整数、F32、F64，底层是它们的区分类型，以及字段都是这些类型的记录（types.md 9.3）";
        let mut spans: Vec<(u64, u64, &str)> = Vec::new();
        for fl in &mb.fields {
            let t = self.conv(self.f, &fl.ty, &[], true);
            if fl.ty.terms.iter().any(|tt| tt.refine.is_some()) {
                self.report(
                    diag("X0612", fl.ty.pos, format!("膜的字段 `{}` 的类型不能带范围或长度限制", fl.name.name))
                        .hint("限制只在 X 里检查，开放这块内存的程序不知道它；需要时读出来以后自己检查"),
                );
                continue;
            }
            let lay = match self.shm_layout(&t, &mut HashMap::new()) {
                Some(Ok(l)) => l,
                Some(Err(why)) => {
                    self.report(diag("X0612", fl.ty.pos, format!("膜的字段 `{}` 不能放进共享内存：{why}", fl.name.name)).hint(hint));
                    continue;
                }
                None => continue,
            };
            let Some(at) = offset_value(&fl.offset) else {
                self.report(diag("X0613", fl.name.pos, format!("膜的字段 `{}` 的偏移 {} 太大", fl.name.name, fl.offset)));
                continue;
            };
            let (size, align) = lay;
            if at % align != 0 {
                self.report(
                    diag("X0613", fl.name.pos, format!("膜的字段 `{}` 的偏移 {} 没有按 `{t}` 的对齐（{align} 字节）放", fl.name.name, fl.offset))
                        .hint(format!("偏移要是 {align} 的整数倍；和对方程序里这个字段的实际位置核对一下")),
                );
                continue;
            }
            let end = at.saturating_add(size);
            if let Some(&(_, _, other)) = spans.iter().find(|(a, b, _)| at < *b && *a < end && size > 0) {
                self.report(
                    diag("X0614", fl.name.pos, format!("膜的字段 `{}`（{} 起 {size} 字节）和 `{other}` 重叠", fl.name.name, fl.offset))
                        .hint("每个字节只能属于一个字段"),
                );
                continue;
            }
            spans.push((at, end, fl.name.name.as_str()));
        }
    }

    /// 能放进共享内存的类型的（大小，对齐）；不能放时给出原因；类型本身有错（已经报过）时为 `None`。
    fn shm_layout(&mut self, t: &Ty, seen: &mut HashMap<Ty, Option<(u64, u64)>>) -> Option<Result<(u64, u64), String>> {
        let ok = |n: u64| Some(Ok((n, n)));
        match t {
            Ty::Unknown => None,
            Ty::Bool => ok(1),
            Ty::Int(k) => ok(u64::from(k.bits() / 8)),
            Ty::Float(FloatK::F32) => ok(4),
            Ty::Float(FloatK::F64) => ok(8),
            Ty::Str | Ty::Bytes | Ty::List(_) | Ty::Map(..) => Some(Err(format!("`{t}` 的内容在 X 的内存里，别的程序读不到"))),
            Ty::Adt(id, args) => {
                // None 只代表当前递归路径上的类型。兄弟字段复用已经算完的布局。
                if let Some(layout) = seen.get(t) {
                    return layout.map(Ok);
                }
                seen.insert(t.clone(), None);
                let layout = match self.adt_kind(id) {
                    Some(DefKind::Distinct) => {
                        let refined = self.cx.def(id.m, &id.name).is_some_and(|d| {
                            matches!(self.cx.item(&d), ItemKind::Distinct(dd) if dd.ty.terms.iter().any(|tt| tt.refine.is_some()))
                        });
                        if refined {
                            return Some(Err(format!("区分类型 `{t}` 带范围或长度限制")));
                        }
                        let b = self.distinct_base(id)?;
                        self.shm_layout(&b, seen)
                    }
                    Some(DefKind::Record) => {
                        let mut off = 0u64;
                        let mut align = 1u64;
                        for (fname, ft) in self.record_fields(id, args).unwrap_or_default() {
                            match self.shm_layout(&ft, seen)? {
                                Ok((sz, al)) => {
                                    let Some(end) = off.div_ceil(al).checked_mul(al).and_then(|start| start.checked_add(sz)) else {
                                        return Some(Err(format!("记录 `{t}` 的大小超出范围")));
                                    };
                                    off = end;
                                    align = align.max(al);
                                }
                                Err(why) => return Some(Err(format!("记录 `{t}` 的字段 `{fname}`：{why}"))),
                            }
                        }
                        Some(off.div_ceil(align).checked_mul(align).map(|size| (size, align))
                            .ok_or_else(|| format!("记录 `{t}` 的大小超出范围")))
                    }
                    _ => Some(Err(format!("`{t}` 的布局由 X 决定（带标签），别的程序不该按字节读写"))),
                };
                if let Some(Ok(dimensions)) = layout {
                    seen.insert(t.clone(), Some(dimensions));
                }
                layout
            }
            _ => Some(Err(format!("`{t}` 不是共享内存支持的类型"))),
        }
    }

    // ------------------------------------------------------------ 能力：相等、大小、哈希

    fn has(&mut self, t: &Ty, ab: Ab) -> bool {
        let mut seen = HashSet::new();
        self.has_in(t, ab, &mut seen)
    }

    fn has_in(&mut self, t: &Ty, ab: Ab, seen: &mut HashSet<TypeId>) -> bool {
        let t = self.zonk(t);
        match &t {
            Ty::Unknown | Ty::Var(_) | Ty::Never => true,
            Ty::Param(n) => {
                let bs = self.gens.iter().find(|(g, _)| g == n).map(|(_, b)| b.clone()).unwrap_or_default();
                match ab {
                    Ab::Eq => bs.iter().any(|b| b == "Eq" || b == "Order"),
                    Ab::Order => bs.iter().any(|b| b == "Order"),
                    Ab::Hash => bs.iter().any(|b| b == "Hash"),
                    Ab::Json => bs.iter().any(|b| b == "Json"),
                }
            }
            _ if ab == Ab::Json => self.json_bad(&t, &mut Vec::new()).is_none(),
            Ty::Int(_) | Ty::Char | Ty::Str => true,
            Ty::Bool | Ty::Bytes | Ty::Unit => ab != Ab::Order,
            Ty::Float(_) | Ty::Duration | Ty::Tokens => ab != Ab::Hash,
            Ty::RangeErr | Ty::OverBudget => ab == Ab::Eq,
            Ty::List(x) | Ty::Opt(x) | Ty::Preview(x) => ab == Ab::Eq && self.has_in(x, ab, seen),
            Ty::Map(k, v) | Ty::Res(k, v) => ab == Ab::Eq && self.has_in(k, ab, seen) && self.has_in(v, ab, seen),
            Ty::Union(xs) => {
                if ab != Ab::Eq {
                    return false;
                }
                for x in xs {
                    if !self.has_in(x, ab, seen) {
                        return false;
                    }
                }
                true
            }
            Ty::Anon(fs) => {
                if ab != Ab::Eq {
                    return false;
                }
                for (_, x) in fs {
                    if !self.has_in(x, ab, seen) {
                        return false;
                    }
                }
                true
            }
            Ty::Adt(id, args) => {
                if !seen.insert(id.clone()) {
                    return true;
                }
                let parts: Vec<Ty> = match self.adt_kind(id) {
                    Some(DefKind::Distinct) => match self.distinct_base(id) {
                        Some(b) => vec![b],
                        None => return true,
                    },
                    Some(DefKind::Record) if ab != Ab::Order => {
                        self.record_fields(id, args).unwrap_or_default().into_iter().map(|(_, t)| t).collect()
                    }
                    Some(DefKind::Choice) if ab != Ab::Order => self
                        .variants(id, args)
                        .unwrap_or_default()
                        .into_iter()
                        .flat_map(|(_, fs)| fs.unwrap_or_default().into_iter().map(|(_, t)| t))
                        .collect(),
                    _ => return false,
                };
                for p in parts {
                    if !self.has_in(&p, ab, seen) {
                        return false;
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// 会占内存的值：存进线里要写 `copy`。
    fn heap(&mut self, t: &Ty, seen: &mut HashSet<TypeId>) -> bool {
        let t = self.zonk(t);
        match &t {
            Ty::Str | Ty::Bytes | Ty::List(_) | Ty::Map(..) | Ty::Param(_) => true,
            Ty::Opt(x) | Ty::Preview(x) => self.heap(x, seen),
            Ty::Res(x, e) => self.heap(x, seen) || self.heap(e, seen),
            Ty::Union(xs) => {
                for x in xs {
                    if self.heap(x, seen) {
                        return true;
                    }
                }
                false
            }
            Ty::Anon(fs) => {
                for (_, x) in fs {
                    if self.heap(x, seen) {
                        return true;
                    }
                }
                false
            }
            Ty::Adt(id, args) => {
                if !seen.insert(id.clone()) {
                    return false;
                }
                let parts: Vec<Ty> = match self.adt_kind(id) {
                    Some(DefKind::Distinct) => self.distinct_base(id).into_iter().collect(),
                    Some(DefKind::Record) => self.record_fields(id, args).unwrap_or_default().into_iter().map(|(_, t)| t).collect(),
                    Some(DefKind::Choice) => self
                        .variants(id, args)
                        .unwrap_or_default()
                        .into_iter()
                        .flat_map(|(_, fs)| fs.unwrap_or_default().into_iter().map(|(_, t)| t))
                        .collect(),
                    _ => Vec::new(),
                };
                for p in parts {
                    if self.heap(&p, seen) {
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    // ------------------------------------------------------------ 签名

    fn fn_sig(&mut self, file: FileId, s: &FnSig, outer: &[String]) -> Signature {
        let generics = with_bounds(outer, &s.generics);
        let gens: Vec<String> = generics.iter().map(|(n, _)| n.clone()).collect();
        let mut params = Vec::new();
        for p in &s.params {
            params.push((p.name.name.clone(), self.conv(file, &p.ty, &gens, false)));
        }
        let ret = match &s.ret {
            Some(t) => self.conv(file, t, &gens, false),
            None => Ty::Unit,
        };
        Signature {
            label: format!("`{}`", s.name.name),
            generics,
            outer: outer.len(),
            params,
            ret,
            pay: s.uses.contains(&Effect::Pay),
            fire: s.uses.contains(&Effect::Fire),
            reweave: s.uses.contains(&Effect::Reweave),
            ..Signature::default()
        }
    }

    fn act_sig(&mut self, file: FileId, s: &ActSig) -> Signature {
        let gens: Vec<String> = s.generics.iter().map(|g| g.name.name.clone()).collect();
        let mut params = Vec::new();
        for p in &s.params {
            params.push((p.name.name.clone(), self.conv(file, &p.ty, &gens, false)));
        }
        let ret = match &s.ret {
            Some(t) => self.conv(file, t, &gens, false),
            None => Ty::Unit,
        };
        Signature {
            label: format!("`{}`", s.name.name),
            generics: s.generics.iter().map(|g| (g.name.name.clone(), g.bounds.iter().map(|b| b.name.clone()).collect())).collect(),
            params,
            ret,
            act: true,
            commutes: s.commutes,
            ..Signature::default()
        }
    }

    fn tool_sig(&mut self, file: FileId, t: &Tool) -> Signature {
        let mut params = Vec::new();
        for p in &t.params {
            params.push((p.name.name.clone(), self.conv(file, &p.ty, &[], false)));
        }
        let ret = match &t.ret {
            Some(r) => self.conv(file, r, &[], false),
            None => Ty::Unit,
        };
        Signature {
            label: format!("工具 `{}`", t.name.name),
            params,
            ret,
            pay: t.uses.contains(&Effect::Pay),
            fire: t.uses.contains(&Effect::Fire),
            reweave: t.uses.contains(&Effect::Reweave),
            ..Signature::default()
        }
    }

    /// `fn (s: Stack[T]) ...` 里接收者类型的参数 `T`：沿用类型的泛型参数。
    fn recv_gens(&self, file: FileId, ty: &Type) -> Vec<String> {
        let Some(tt) = ty.terms.first() else { return Vec::new() };
        tt.args
            .iter()
            .filter_map(|a| {
                let x = a.terms.first()?;
                let plain = a.terms.len() == 1 && x.path.len() == 1 && x.args.is_empty();
                (plain && matches!(self.head(file, &x.path, &[]), Head::Missing)).then(|| x.path[0].name.clone())
            })
            .collect()
    }

    fn method_sig(&mut self, file: FileId, fd: &FnDecl) -> Signature {
        match &fd.owner {
            Some(FnOwner::Receiver { ty, mutable, .. }) => {
                let rg = self.recv_gens(file, ty);
                let mut s = self.fn_sig(file, &fd.sig, &rg);
                let all: Vec<String> = s.generics.iter().map(|(n, _)| n.clone()).collect();
                s.recv = Some(self.conv(file, ty, &all, false));
                s.recv_mut = *mutable;
                s.label = format!("方法 `{}`", fd.sig.name.name);
                s
            }
            _ => self.fn_sig(file, &fd.sig, &[]),
        }
    }

    fn member_sig(&mut self, i: usize) -> Signature {
        let Some(st) = &self.strand else { return Signature::default() };
        let mm: &'w Member_ = &st.ast.members[i];
        match &mm.kind {
            MemberKind::Fn(fd) => self.fn_sig(self.f, &fd.sig, &[]),
            MemberKind::Act(a) => self.act_sig(self.f, &a.sig),
            MemberKind::Tool(t) => self.tool_sig(self.f, t),
            _ => Signature::default(),
        }
    }

    fn iface_member(&mut self, id: &TypeId, name: &str) -> Option<Signature> {
        let d = self.cx.def(id.m, &id.name)?;
        let ItemKind::Interface(i) = self.cx.item(&d) else { return None };
        for im in &i.members {
            match &im.sig {
                ast::Sig::Fn(s) if s.name.name == name => return Some(self.fn_sig(d.file, s, &[])),
                ast::Sig::Act(a) if a.name.name == name => return Some(self.act_sig(d.file, a)),
                _ => {}
            }
        }
        None
    }

    #[allow(clippy::type_complexity)]
    fn inst(&mut self, sig: &Signature) -> (HashMap<String, Ty>, Vec<(String, Ty)>, Ty, Option<Ty>, Vec<(Ty, Vec<String>)>) {
        let mut map = HashMap::new();
        let mut bounds = Vec::new();
        for (g, bs) in &sig.generics {
            let v = self.inf.fresh();
            if !bs.is_empty() {
                bounds.push((v.clone(), bs.clone()));
            }
            map.insert(g.clone(), v);
        }
        let params = sig.params.iter().map(|(n, t)| (n.clone(), t.subst(&map))).collect();
        let ret = sig.ret.subst(&map);
        let recv = sig.recv.as_ref().map(|r| r.subst(&map));
        (map, params, ret, recv, bounds)
    }

    // ------------------------------------------------------------ 声明

    fn item(&mut self, item: &'w Item) {
        self.body = Body::new(Kind::Init, Ty::Unknown);
        self.loops = 0;
        match &item.kind {
            ItemKind::Strand(s) => self.strand(s),
            ItemKind::Interface(i) => {
                for im in &i.members {
                    match &im.sig {
                        ast::Sig::Fn(s) => self.sig_types(&s.generics, &s.params, &s.ret),
                        ast::Sig::Act(a) => self.sig_types(&a.generics, &a.params, &a.ret),
                    }
                }
                self.iface_decl(i);
            }
            ItemKind::Record(r) => {
                let g: Vec<String> = r.generics.iter().map(|g| g.name.name.clone()).collect();
                let mut parts = Vec::new();
                let mut endless = false;
                for fl in &r.fields {
                    let t = self.conv(self.f, &fl.ty, &g, true);
                    endless |= self.endless(&r.name, Some(&fl.name), &t, fl.ty.pos);
                    parts.push(t);
                }
                if !endless {
                    self.fit_declared(&r.name, &parts);
                }
            }
            ItemKind::Choice(c) => {
                let g: Vec<String> = c.generics.iter().map(|g| g.name.name.clone()).collect();
                let mut parts = Vec::new();
                let mut endless = false;
                for v in &c.variants {
                    for p in v.fields.iter().flatten() {
                        let t = self.conv(self.f, &p.ty, &g, true);
                        endless |= self.endless(&c.name, Some(&p.name), &t, p.ty.pos);
                        parts.push(t);
                    }
                }
                if !endless {
                    self.fit_declared(&c.name, &parts);
                }
            }
            ItemKind::Distinct(d) => {
                let t = self.conv(self.f, &d.ty, &[], true);
                if !self.endless(&d.name, None, &t, d.ty.pos) {
                    self.fit_declared(&d.name, &[t]);
                }
            }
            ItemKind::Membrane(mb) => self.membrane_decl(mb),
            ItemKind::Fn(fd) => self.fn_decl(fd, false),
            ItemKind::Act(a) => self.act(a, false),
            ItemKind::Const(c) => self.const_decl(c, false),
            ItemKind::Test(t) => {
                self.body = Body { pay: true, fire: true, ..Body::new(Kind::Test, Ty::Unit) };
                self.block(&t.body);
            }
        }
    }

    fn sig_types(&mut self, generics: &[GenParam], params: &[Param], ret: &Option<Type>) {
        let g: Vec<String> = generics.iter().map(|g| g.name.name.clone()).collect();
        for p in params {
            self.conv(self.f, &p.ty, &g, true);
        }
        if let Some(r) = ret {
            self.conv(self.f, r, &g, true);
        }
    }

    fn missing_return(&mut self, ret: &Ty, body: &Block, name: &Ident, what: &str) {
        if matches!(ret, Ty::Unit | Ty::Unknown | Ty::Never) || Self::diverges(body) {
            return;
        }
        self.report(
            diag("X0340", name.pos, format!("{what} `{}` 要返回 {ret}，但可能走到结尾也没有 return", name.name))
                .hint("在每条路径的最后写 `return 值`；确实走不到的地方写 `fail(\"原因\")`"),
        );
    }

    fn fn_decl(&mut self, fd: &'w FnDecl, strand_code: bool) {
        let saved = self.gens.clone();
        let mut recv: Option<(String, Ty, bool)> = None;
        let rg = match &fd.owner {
            Some(FnOwner::Receiver { ty, .. }) => self.recv_gens(self.f, ty),
            _ => Vec::new(),
        };
        self.gens.extend(with_bounds(&rg, &fd.sig.generics));
        if let Some(FnOwner::Receiver { name, ty, mutable }) = &fd.owner {
            let gn = self.gen_names();
            let rt = self.conv(self.f, ty, &gn, true);
            recv = Some((name.name.clone(), rt, *mutable));
        }
        let gn = self.gen_names();
        let mut params = Vec::new();
        for p in &fd.sig.params {
            params.push((p.name.name.clone(), self.conv(self.f, &p.ty, &gn, true)));
        }
        let ret = match &fd.sig.ret {
            Some(t) => self.conv(self.f, t, &gn, true),
            None => Ty::Unit,
        };
        self.body = Body {
            pay: fd.sig.uses.contains(&Effect::Pay),
            fire: fd.sig.uses.contains(&Effect::Fire),
            reweave: fd.sig.uses.contains(&Effect::Reweave),
            strand_code,
            ..Body::new(Kind::Fn, ret.clone())
        };
        self.loops = 0;
        self.push();
        if let Some((n, t, m)) = recv {
            self.bind(&n, t, m, "接收者");
        }
        if fd.native {
            // 原生函数只有签名（std.md 第 1 节）。
            self.pop();
            let pos = fd.sig.name.pos;
            if !self.cx.w.is_std(self.m) {
                self.report(
                    diag("X0164", pos, format!("`native fn {}` 只能写在标准库里", fd.sig.name.name))
                        .hint("原生函数由标准库的原生部分实现；自己的代码请写成带函数体的 fn"),
                );
            } else if (!fd.sig.generics.is_empty() && self.cx.w.std_mods.get("json") != Some(&self.m)) || !fd.sig.uses.is_empty() {
                // `std.json` 的几个由降级按实际的类型生成（std.md 第 9 节）。
                self.report(diag("X0164", pos, "native fn 不能有泛型参数，也不能写 uses"));
            }
            self.gens = saved;
            return;
        }
        for (n, t) in params {
            self.bind(&n, t, false, "参数");
        }
        self.block(&fd.body);
        self.pop();
        self.missing_return(&ret, &fd.body, &fd.sig.name, "函数");
        self.gens = saved;
    }

    fn act(&mut self, a: &'w ActDecl, strand_code: bool) {
        let saved = self.gens.clone();
        self.gens.extend(a.sig.generics.iter().map(|g| (g.name.name.clone(), g.bounds.iter().map(|b| b.name.clone()).collect())));
        let gn = self.gen_names();
        let mut params = Vec::new();
        for p in &a.sig.params {
            params.push((p.name.name.clone(), self.conv(self.f, &p.ty, &gn, true)));
        }
        let ret = match &a.sig.ret {
            Some(t) => self.conv(self.f, t, &gn, true),
            None => Ty::Unit,
        };
        self.body = Body { strand_code, ..Body::new(Kind::ActFwd, ret.clone()) };
        self.loops = 0;
        self.push();
        for (n, t) in &params {
            self.bind(n, t.clone(), false, "参数");
        }
        self.block(&a.forward);
        self.pop();
        self.missing_return(&ret, &a.forward, &a.sig.name, "act");
        self.body = Body { strand_code, ..Body::new(Kind::ActBwd, Ty::Unit) };
        self.push();
        for (n, t) in params {
            self.bind(&n, t, false, "参数");
        }
        if let Some(b) = &a.backward_arg {
            self.bind(&b.name, ret, false, "backward 的绑定");
        }
        self.block(&a.backward);
        self.pop();
        self.gens = saved;
    }

    fn tool(&mut self, t: &'w Tool) {
        let mut params = Vec::new();
        for p in &t.params {
            params.push((p.name.name.clone(), self.conv(self.f, &p.ty, &[], true)));
        }
        let ret = match &t.ret {
            Some(r) => self.conv(self.f, r, &[], true),
            None => Ty::Unit,
        };
        let preview = match &ret {
            Ty::Preview(x) => Some((**x).clone()),
            _ => None,
        };
        let has_draft = t.body.stmts.iter().any(|s| matches!(s.kind, StmtKind::Draft(_)));
        let has_apply = t.body.stmts.iter().any(|s| matches!(s.kind, StmtKind::Apply { .. }));
        if has_draft && preview.is_none() {
            self.report(
                diag("X0407", t.name.pos, format!("工具 `{}` 有 draft，返回类型要写成 Preview[草稿的类型]", t.name.name))
                    .hint("例如 `-> Preview[Snapshot[Gray8]]`"),
            );
        }
        if preview.is_some() && !(has_draft && has_apply) {
            self.report(
                diag("X0407", t.name.pos, format!("工具 `{}` 返回 Preview，要写 draft 和 apply", t.name.name))
                    .hint("draft 里用 return 交出草稿，apply(草稿) 里提交"),
            );
        }
        let hint = "模型用 JSON 传参数、看结果（agent.md 第 2 节）；接口、膜、线、函数编码不了，Option 里面的值也不能是会编码成 null 的类型（Unit、RangeErr、OverBudget、Option）；任意的 JSON 写成 String，在工具里用 json.parse 解析";
        for (p, (_, ty)) in t.params.iter().zip(&params) {
            if let Some(why) = self.tool_json_bad(ty) {
                self.report(diag("X0409", p.ty.pos, format!("工具 `{}` 的参数 `{}` 不能编码成 JSON：{why}", t.name.name, p.name.name)).hint(hint));
            }
        }
        if let Some(r) = &t.ret {
            if let Some(why) = self.tool_json_bad(&ret) {
                self.report(diag("X0409", r.pos, format!("工具 `{}` 的结果不能编码成 JSON：{why}", t.name.name)).hint(hint));
            }
        }
        self.body = Body {
            pay: t.uses.contains(&Effect::Pay),
            fire: t.uses.contains(&Effect::Fire),
            reweave: t.uses.contains(&Effect::Reweave),
            strand_code: true,
            preview: preview.clone(),
            ..Body::new(Kind::Tool, if preview.is_some() { Ty::Unit } else { ret.clone() })
        };
        self.loops = 0;
        self.push();
        for (n, ty) in params {
            self.bind(&n, ty, false, "参数");
        }
        self.block(&t.body);
        self.pop();
        if preview.is_none() && !has_draft {
            self.missing_return(&ret, &t.body, &t.name, "工具");
        }
    }

    fn strand(&mut self, s: &'w Strand) {
        let id = TypeId { m: self.m, name: s.name.name.clone() };
        let mut members = HashMap::new();
        for (i, mm) in s.members.iter().enumerate() {
            let entry = match &mm.kind {
                MemberKind::Need(n) => Some((n.key.name.clone(), Member::Need { ty: self.iface_ty(&n.iface), optional: n.optional, many: n.many })),
                MemberKind::Give(g) => Some((g.key.name.clone(), Member::Give(self.iface_ty(&g.iface)))),
                MemberKind::Keep(k) => Some((k.name.name.clone(), Member::Keep(self.conv(self.f, &k.ty, &[], false)))),
                MemberKind::Var(v) => Some((v.name.name.clone(), Member::Var(self.conv(self.f, &v.ty, &[], false)))),
                MemberKind::Const(c) => Some((c.name.name.clone(), Member::Const(c))),
                MemberKind::Fn(fd) => Some((fd.sig.name.name.clone(), Member::Callable(i))),
                MemberKind::Act(a) => Some((a.sig.name.name.clone(), Member::Callable(i))),
                MemberKind::Tool(t) => Some((t.name.name.clone(), Member::Callable(i))),
                _ => None,
            };
            if let Some((n, m)) = entry {
                members.entry(n).or_insert(m);
            }
        }
        self.strand = Some(StrandCx { id, ast: s, members });
        for mm in &s.members {
            self.body = Body::new(Kind::Init, Ty::Unknown);
            self.loops = 0;
            match &mm.kind {
                MemberKind::Keep(k) => {
                    let t = self.conv(self.f, &k.ty, &[], true);
                    self.check(&k.init, &t);
                }
                MemberKind::Var(v) => {
                    let t = self.conv(self.f, &v.ty, &[], true);
                    self.check(&v.init, &t);
                }
                MemberKind::Const(c) => self.const_decl(c, false),
                MemberKind::Weave(b) => {
                    self.body = Body::new(Kind::Weave, Ty::Unit);
                    self.block(b);
                }
                MemberKind::During(d) => {
                    self.body = Body::new(Kind::Weave, Ty::Unit);
                    self.during_block(d);
                }
                MemberKind::Fn(fd) => self.fn_decl(fd, true),
                MemberKind::Act(a) => self.act(a, true),
                MemberKind::Tool(t) => self.tool(t),
                MemberKind::Migrate(mg) => self.migrate(mg, s),
                MemberKind::Need(n) if n.many => self.many_decl(&n.key, &n.iface, n.optional),
                MemberKind::Give(g) if g.many => self.many_decl(&g.key, &g.iface, false),
                MemberKind::Need(_) | MemberKind::Give(_) => {}
            }
        }
        self.strand = None;
    }

    /// `migrate 名字 from 旧类型 as old { ... }`（types.md 9.5）：换线时把旧版本的 `keep` 换成现在的类型。
    fn migrate(&mut self, mg: &'w Migrate, s: &'w Strand) {
        let n = &mg.keep.name;
        let from = self.conv(self.f, &mg.from, &[], true);
        let keep = s.members.iter().find_map(|mm| match &mm.kind {
            MemberKind::Keep(k) if k.name.name == *n => Some(k),
            _ => None,
        });
        let is_var = s.members.iter().any(|mm| matches!(&mm.kind, MemberKind::Var(v) if v.name.name == *n));
        let ret = match keep {
            Some(k) => self.conv(self.f, &k.ty, &[], false),
            None => {
                let dg = if is_var {
                    diag("X0412", mg.keep.pos, format!("`{n}` 是 var，换线时不交接，不能写 migrate"))
                        .hint(format!("要在换线时保留它，把它改成 `keep {n}: ...`"))
                } else {
                    diag("X0412", mg.keep.pos, format!("这根线没有叫 `{n}` 的 keep"))
                };
                self.report(dg);
                Ty::Unknown
            }
        };
        if keep.is_some() && !matches!(from, Ty::Unknown) {
            if from == ret {
                self.report(
                    diag("X0413", mg.from.pos, format!("迁移的来源和 keep `{n}` 现在的类型相同，这个 migrate 不会被用到"))
                        .hint("类型没变时换线会原样带过去；from 后面写旧版本的类型"),
                );
            } else {
                // 同一个 keep 的、来源类型相同的 migrate 只能有一个。
                let earlier = s.members.iter().take_while(|mm| !matches!(&mm.kind, MemberKind::Migrate(x) if std::ptr::eq(x, mg)));
                for mm in earlier {
                    if let MemberKind::Migrate(o) = &mm.kind {
                        if o.keep.name == *n && self.conv(self.f, &o.from, &[], false) == from {
                            self.report(diag("X0413", mg.from.pos, format!("keep `{n}` 已经有一个来源是 {from} 的 migrate")));
                            break;
                        }
                    }
                }
            }
        }
        self.body = Body::new(Kind::Migrate, ret.clone());
        self.migrating = true;
        self.push();
        self.bind(&mg.binding.name, from, false, "migrate 的绑定");
        self.block(&mg.body);
        self.pop();
        self.migrating = false;
        self.missing_return(&ret, &mg.body, &mg.binding, "migrate");
    }

    /// `migrate` 里用到了线的成员（常量除外）：报 X0414，返回 true。
    fn migrate_member(&mut self, n: &str, mb: &Member, pos: Pos) -> bool {
        if !self.migrating || matches!(mb, Member::Const(_)) {
            return false;
        }
        self.report(diag("X0414", pos, format!("migrate 里不能用线的成员 `{n}`")).hint(MIGRATE_HINT));
        true
    }

    fn during_block(&mut self, d: &'w During) {
        let saved = self.body.clone();
        self.body = Body { strand_code: false, ..Body::new(Kind::During, Ty::Unit) };
        let n = &d.dep.name;
        if matches!(self.member(n), Some(Member::Need { many: true, .. })) {
            self.report(
                diag("X0455", d.dep.pos, format!("`{n}` 可能对应几根线，不能写 `during {n}`"))
                    .hint("要在某一根来去时做事，让那根线自己在织入体里调用你提供的接口，用 act 登记，走的时候自动撤销"),
            );
        }
        self.during.push(n.clone());
        self.block(&d.body);
        self.during.pop();
        self.body = saved;
    }

    // ------------------------------------------------------------ 语句

    fn block(&mut self, b: &'w Block) {
        self.block_depth += 1;
        self.push();
        for s in &b.stmts {
            self.has_resources |= s.resource;
            self.stmt(s);
        }
        self.pop();
        self.block_depth -= 1;
        if self.block_depth == 0 && std::mem::take(&mut self.has_resources) {
            resource::check(b, &self.typed, self.cx, &mut self.diags);
        }
    }

    fn diverges(b: &Block) -> bool {
        b.stmts.iter().any(|s| match &s.kind {
            StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => true,
            StmtKind::Expr { expr, undo: None } => Self::expr_diverges(expr),
            StmtKind::Hold(body) => Self::diverges(body),
            StmtKind::If { arms, else_: Some(e) } => arms.iter().all(|(_, b)| Self::diverges(b)) && Self::diverges(e),
            _ => false,
        })
    }

    fn expr_diverges(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Call { callee, .. } => matches!(&callee.kind, ExprKind::Name(n) if n == "fail"),
            ExprKind::Paren(x) => Self::expr_diverges(x),
            ExprKind::Match { arms, .. } => {
                !arms.is_empty()
                    && arms.iter().all(|a| match &a.body {
                        ArmBody::Expr(x) => Self::expr_diverges(x),
                        ArmBody::Block(b) => Self::diverges(b),
                    })
            }
            _ => false,
        }
    }

    /// 声明的类型里还有推断不出的部分：报 X0323，剩下的当作未知。
    fn settle(&mut self, t: Ty, name: &Ident) -> Ty {
        let z = self.zonk(&t);
        if !z.has_var() {
            return z;
        }
        // 报过太长的类型当作不知道，用到它的也推断不出来。
        if self.long != Some(self.owner) {
            self.report(
                diag("X0323", name.pos, format!("推断不出 `{}` 的类型", name.name))
                    .hint("写出类型，例如 `var xs: List[I64] = []`、`const r: Result[I64, ParseErr] = ok(1)`"),
            );
        }
        z.map(&|x| matches!(x, Ty::Var(_)).then_some(Ty::Unknown))
    }

    /// 模块（第 `file` 个文件里的）或这根线的常量的类型。没写类型就看值；值里可以用到别的常量。
    fn const_ty(&mut self, file: FileId, c: &'w ConstDecl, strand: Option<StrandCx<'w>>) -> Ty {
        let declared = c.ty.as_ref().map(|t| self.conv(file, t, &[], false));
        let lit = lit_default(&c.value);
        if lit != Ty::Unknown {
            return declared.unwrap_or(lit);
        }
        let cx = self.cx;
        let k = key(c);
        {
            let mut cs = cx.consts.borrow_mut();
            if let Some(t) = cs.done.get(&k) {
                return t.clone();
            }
            if let Some(i) = cs.doing.iter().position(|d| *d == k) {
                let ring = cs.doing[i..].to_vec();
                cs.loops.extend(ring);
                return declared.unwrap_or(Ty::Unknown);
            }
            cs.doing.push(k);
        }
        // 另起一份来看，这里报的错不要：检查到这个常量的声明时会报。
        let mut fx = Fx::blank(cx, file);
        fx.strand = strand;
        let t = match declared {
            Some(d) => {
                fx.check(&c.value, &d);
                d
            }
            None => {
                let t = fx.expr(&c.value, None);
                fx.zonk(&t).map(&|x| matches!(x, Ty::Var(_)).then_some(Ty::Unknown))
            }
        };
        fx.const_len(c);
        let mut cs = cx.consts.borrow_mut();
        cs.doing.pop();
        cs.done.insert(k, t.clone());
        t
    }

    fn strand_const(&mut self, c: &'w ConstDecl) -> Ty {
        let strand = self.strand.clone();
        self.const_ty(self.f, c, strand)
    }

    fn const_decl(&mut self, c: &'w ConstDecl, local: bool) {
        if !local {
            self.strand_const(c);
            self.long_const(c);
            if self.cx.consts.borrow().loops.contains(&key(c)) {
                self.report(
                    diag("X0327", c.name.pos, format!("常量 `{}` 的值绕了一圈又用到它自己，算不出来", c.name.name)).hint("把其中一个常量写成具体的值"),
                );
            }
        }
        let gn = self.gen_names();
        let declared = c.ty.as_ref().map(|t| self.conv(self.f, t, &gn, true));
        let t = match &c.else_ {
            None => match &declared {
                Some(d) => {
                    self.check(&c.value, d);
                    d.clone()
                }
                None => self.expr(&c.value, None),
            },
            Some(el) => {
                let vt = self.expr(&c.value, None);
                let (inner, errt) = match self.zonk(&vt) {
                    Ty::Opt(x) => (*x, None),
                    Ty::Res(x, e) => (*x, Some(*e)),
                    Ty::Unknown | Ty::Never => (Ty::Unknown, Some(Ty::Unknown)),
                    other => {
                        self.report(
                            diag("X0351", c.value.pos, format!("else 只能用于 Option 或 Result，这里是 {other}"))
                                .hint("值一定存在时直接写 `const x = 值`"),
                        );
                        (Ty::Unknown, Some(Ty::Unknown))
                    }
                };
                if let (Some(b), None) = (&el.binding, &errt) {
                    self.report(
                        diag("X0351", b.pos, format!("Option 没有错误值，else 后面不能写 `|{}|`", b.name)).hint("删掉 `|...|`，写成 `else { ... }`"),
                    );
                }
                self.push();
                if let Some(b) = &el.binding {
                    self.bind(&b.name, errt.clone().unwrap_or(Ty::Unknown), false, "else 的绑定");
                }
                self.block(&el.body);
                self.pop();
                if !Self::diverges(&el.body) {
                    self.report(
                        diag("X0341", el.body.pos, format!("else 块走到结尾后会继续往下执行，这时 `{}` 没有值", c.name.name))
                            .hint("else 块的最后要写 return、fail(...)、break 或 continue"),
                    );
                }
                match &declared {
                    Some(d) => {
                        if !self.inf.assign(&inner, d) {
                            let (a, x) = (self.zonk(&inner), self.zonk(d));
                            self.report(diag("X0320", c.value.pos, format!("这里需要 {x}，else 前面的值取出来是 {a}")));
                        }
                        d.clone()
                    }
                    None => inner,
                }
            }
        };
        let t = self.settle(t, &c.name);
        self.typed.binds.insert(key(&c.name), t.clone());
        if local {
            self.bind(&c.name.name, t, false, "常量");
        }
    }

    fn stmt(&mut self, s: &'w Stmt) {
        match &s.kind {
            StmtKind::Const(c) => self.const_decl(c, true),
            StmtKind::Var { name, ty, value } => {
                let gn = self.gen_names();
                let t = match ty {
                    Some(t) => {
                        let t = self.conv(self.f, t, &gn, true);
                        self.check(value, &t);
                        t
                    }
                    None => self.expr(value, None),
                };
                let t = self.settle(t, name);
                self.typed.binds.insert(key(name), t.clone());
                self.bind(&name.name, t, true, "变量");
            }
            StmtKind::Set { place, value } => self.set(place, value),
            StmtKind::RevAssign { place, value } => self.rev_assign(place, value, s.pos),
            StmtKind::If { arms, else_ } => {
                for (c, b) in arms {
                    self.check(c, &Ty::Bool);
                    self.block(b);
                }
                if let Some(b) = else_ {
                    self.block(b);
                }
            }
            StmtKind::For { var, iter, body } => self.for_(var, iter, body),
            StmtKind::While { cond, body } => {
                self.check(cond, &Ty::Bool);
                self.loops += 1;
                self.block(body);
                self.loops -= 1;
            }
            StmtKind::Trial { body, otherwise } => {
                self.block(body);
                if let Some(o) = otherwise {
                    self.block(o);
                }
            }
            StmtKind::Hold(b) => self.block(b),
            StmtKind::During(d) => self.during_block(d),
            StmtKind::Return(v) => self.ret(v.as_ref(), s.pos),
            StmtKind::Break | StmtKind::Continue => {
                if self.loops == 0 {
                    let kw = if matches!(s.kind, StmtKind::Break) { "break" } else { "continue" };
                    self.report(diag("X0342", s.pos, format!("`{kw}` 只能写在 for / while 里")).hint("要结束函数用 return"));
                }
            }
            StmtKind::Require(e) | StmtKind::Expect(e) => {
                self.check(e, &Ty::Bool);
            }
            StmtKind::Wait(e) => match &e.kind {
                ExprKind::Binary { op, lhs, rhs } if matches!(op, BinOp::Eq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) => {
                    self.expr(lhs, None);
                    self.expr(rhs, None);
                    self.report(
                        diag("X0615", e.pos, "`wait` 后面只能写时长，或者 `膜.字段 != 旧值`")
                            .hint("等别的条件：先读一次 `var now = ide.seq`，再循环 `while now < 3 { set now = wait ide.seq != now }`"),
                    );
                }
                _ => {
                    self.check(e, &Ty::Duration);
                }
            },
            StmtKind::Provide { key, value } => self.provide(key, value),
            StmtKind::Fire { action, compensate, bind, after_quiet } => {
                let it = self.fire(action, compensate.as_ref(), bind.is_some(), *after_quiet, s.pos);
                if let Some(b) = bind {
                    self.typed.binds.insert(key(b), it.clone());
                    self.bind(&b.name, it, false, "常量");
                }
            }
            StmtKind::Draft(b) => {
                let saved = self.body.clone();
                let t = saved.preview.clone().unwrap_or(Ty::Unknown);
                self.body = Body { strand_code: saved.strand_code, ..Body::new(Kind::Draft, t.clone()) };
                let loops = self.loops;
                self.loops = 0;
                self.block(b);
                if !matches!(t, Ty::Unknown | Ty::Unit) && !Self::diverges(b) {
                    self.report(diag("X0340", s.pos, format!("draft 要用 return 交出草稿（{t}）")).hint("在 draft 的最后写 `return 草稿`"));
                }
                self.loops = loops;
                self.body = saved;
            }
            StmtKind::Apply { binding, body } => {
                let saved = self.body.clone();
                let t = saved.preview.clone().unwrap_or(Ty::Unknown);
                self.body = Body { pay: saved.pay, fire: saved.fire, reweave: saved.reweave, strand_code: saved.strand_code, ..Body::new(Kind::Apply, Ty::Unit) };
                self.push();
                self.bind(&binding.name, t, false, "apply 的绑定");
                self.block(body);
                self.pop();
                self.body = saved;
            }
            StmtKind::Expr { expr, undo } => match undo {
                Some(u) => {
                    match &expr.kind {
                        ExprKind::Do(inner) if matches!(inner.kind, ExprKind::Call { .. }) => {
                            self.effect_ctx(Eff::Do, expr.pos);
                            self.call(inner, None, Wraps { do_: true, undo: true, ..Wraps::default() });
                        }
                        _ => {
                            self.expr(expr, None);
                        }
                    }
                    let saved = self.implicit;
                    self.implicit = true;
                    self.expr(u, None);
                    self.implicit = saved;
                }
                None => {
                    let t = match &expr.kind {
                        ExprKind::Match { scrutinee, arms } => self.match_(scrutinee, arms, None, true, expr.pos),
                        _ => self.expr(expr, None),
                    };
                    self.unhandled(&t, expr.pos);
                }
            },
        }
    }

    fn unhandled(&mut self, t: &Ty, pos: Pos) {
        if matches!(self.zonk(t), Ty::Res(..)) {
            self.report(
                diag("X0353", pos, "这个 Result 没有处理：出错时错误会被悄悄丢掉")
                    .hint("用 `?` 交给调用方，用 `match` 分别处理，或者写成 `const x = ... else { ... }`"),
            );
        }
    }

    fn ret(&mut self, v: Option<&'w Expr>, pos: Pos) {
        let ret = self.zonk(&self.body.ret);
        match (v, &ret) {
            (None, Ty::Unit | Ty::Unknown) => {}
            (None, r) => {
                self.report(diag("X0320", pos, format!("这里要返回一个 {r}")).hint("写成 `return 值`"));
            }
            (Some(e), Ty::Unit) => {
                self.expr(e, None);
                self.report(diag("X0320", e.pos, "这里没有返回值，return 后面不能带值").hint("要返回值，先在签名里写 `-> 类型`"));
            }
            (Some(e), r) => {
                let r = r.clone();
                self.check(e, &r);
            }
        }
    }

    /// `need`、`give` 后面的 `many`（types.md 9.6）：只能是普通线提供的接口，不和 `optional` 一起写。
    fn many_decl(&mut self, k: &Ident, r: &IfaceRef, optional: bool) {
        let ty = self.iface_ty(r);
        let n = &k.name;
        let std = |m: ModId| self.cx.w.std_mods.values().any(|&x| x == m);
        let dg = match &ty {
            Ty::Membrane(_) => diag("X0455", k.pos, format!("`{n}` 是膜，不能写 many")).hint("many 只用在接口上：几根线提供同一个接口"),
            Ty::Iface(id) if std(id.m) => {
                diag("X0455", k.pos, format!("标准库的接口 `{}` 不能写 many", id.name)).hint("它由宿主提供，只有一份：去掉 many")
            }
            Ty::Iface(_) if optional => {
                diag("X0455", k.pos, format!("`{n}` 写了 many，不能再写 optional")).hint("many 的依赖一个都没有时也照常运行，循环一次都不执行：去掉 optional")
            }
            _ => return,
        };
        self.report(dg);
    }

    /// `for f in x` 的 `x` 是本线 `many` 的依赖时，它的键。
    fn many_iter(&self, iter: &Expr) -> Option<String> {
        let ExprKind::Name(n) = &iter.kind else { return None };
        (self.local(n).is_none() && matches!(self.member(n), Some(Member::Need { many: true, .. }))).then(|| n.clone())
    }

    /// 不能用在 `for ... in` 以外的 `many` 依赖。
    fn many_misuse(&mut self, n: &str, pos: Pos) {
        self.report(
            diag("X0455", pos, format!("`{n}` 可能对应几根线，只能写在 `for ... in {n}` 里"))
                .hint(format!("挨个调用：`for one in {n} {{ one.成员(...) }}`；一根都没有时循环一次都不执行（types.md 9.6）")),
        );
    }

    fn for_(&mut self, var: &'w Ident, iter: &'w Expr, body: &'w Block) {
        let many = self.many_iter(iter);
        if let Some(k) = &many {
            self.typed.many.insert(key(iter), k.clone());
            self.handle_base(iter);
        }
        let vt = match &iter.kind {
            ExprKind::Binary { op: BinOp::Range | BinOp::RangeIncl, lhs, rhs } => {
                let (l, r) = self.operands(lhs, rhs, None);
                if self.same(&l, &r, iter.pos) {
                    let z = self.zonk(&l);
                    if !matches!(z, Ty::Int(_) | Ty::Unknown) {
                        self.report(diag("X0320", iter.pos, format!("范围的两端要是整数，这里是 {z}")));
                    }
                    z
                } else {
                    Ty::Unknown
                }
            }
            _ => {
                let t = self.expr(iter, None);
                match self.zonk(&t) {
                    Ty::List(x) => *x,
                    t @ Ty::Iface(_) if many.is_some() => t,
                    Ty::Unknown | Ty::Never => Ty::Unknown,
                    Ty::Map(..) => {
                        self.report(diag("X0320", iter.pos, "for 不能直接遍历 Map").hint("遍历 `m.keys()` 或 `m.values()`"));
                        Ty::Unknown
                    }
                    Ty::Str => {
                        self.report(diag("X0320", iter.pos, "for 不能直接遍历 String").hint("遍历字符用 `s.chars()`"));
                        Ty::Unknown
                    }
                    other => {
                        self.report(diag("X0320", iter.pos, format!("for 只能遍历 List 或范围（a..b），这里是 {other}")));
                        Ty::Unknown
                    }
                }
            }
        };
        self.loops += 1;
        self.push();
        self.bind(&var.name, vt, false, "for 变量");
        if let Some(l) = self.scopes.last_mut().and_then(|s| s.last_mut()) {
            l.many = many;
        }
        self.block(body);
        self.pop();
        self.loops -= 1;
    }

    // ------------------------------------------------------------ 修改

    fn root(&self, e: &Expr) -> Root {
        match &e.kind {
            ExprKind::Name(n) => {
                if let Some((i, l)) = self.local(n) {
                    return Root::Local { scope: i, mutable: l.mutable, what: l.what, name: n.clone() };
                }
                if let Some(mb) = self.member(n) {
                    let (mutable, what) = match mb {
                        Member::Var(_) => (true, "线的字段"),
                        Member::Keep(_) => (true, "线的 keep 状态"),
                        Member::Const(_) => (false, "线的常量"),
                        Member::Need { .. } => (false, "依赖"),
                        Member::Give(_) => (false, "give"),
                        Member::Callable(_) => (false, "函数"),
                    };
                    return Root::Member { name: n.clone(), mutable, what };
                }
                Root::Fixed { name: n.clone(), what: "顶层常量" }
            }
            ExprKind::Field { base, name } => {
                if matches!(base.kind, ExprKind::SelfRef) {
                    let fake = Expr { kind: ExprKind::Name(name.name.clone()), pos: name.pos };
                    return self.root(&fake);
                }
                self.root(base)
            }
            ExprKind::Index { base, .. } | ExprKind::Paren(base) => self.root(base),
            _ => Root::Temp,
        }
    }

    /// 记下修改线的字段、局部的 `var` 的地方，供 waits.rs 找出经由调用修改字段的 together 项（X0430）和 `Changes`。
    fn note_write(&mut self, root: &Root, e: &Expr) {
        match root {
            Root::Member { mutable: true, .. } => self.typed.field_writes.insert(key(e)),
            Root::Local { mutable: true, .. } => self.typed.local_writes.insert(key(e)),
            _ => false,
        };
    }

    fn outer_change(&mut self, root: &Root, pos: Pos) {
        let Some(base) = self.together else { return };
        let name = match root {
            Root::Local { scope, name, .. } if *scope < base => name,
            Root::Member { name, .. } => name,
            _ => return,
        };
        self.report(
            diag("X0430", pos, format!("together 的各项同时进行，不能修改块外的 `{name}`"))
                .hint("让每一项只返回结果，等 together 结束后再统一修改"),
        );
    }

    fn immutable(&mut self, root: &Root, pos: Pos, code: &'static str, what_op: &str) {
        let (name, what) = match root {
            Root::Local { mutable: false, what, name, .. } => (name, *what),
            Root::Member { mutable: false, what, name } | Root::Fixed { what, name } => (name, *what),
            Root::Member { mutable: true, name, .. } if self.body.kind == Kind::Draft => {
                let msg = format!("草稿是只读的，draft 里不能修改线的字段 `{name}`");
                self.report(diag("X0712", pos, msg).hint("修改放到 apply 里"));
                return;
            }
            _ => return,
        };
        let hint = match what {
            "接收者" => "要修改接收者，写成 `(var 名字: 类型)`".to_string(),
            "常量" | "变量" => "要修改就把它声明成 var".to_string(),
            _ => format!("{what}不能修改；需要可变的值就另外声明一个 var"),
        };
        self.report(diag(code, pos, format!("`{name}` 是{what}，不能{what_op}")).hint(hint));
    }

    fn set(&mut self, place: &'w Expr, value: &'w Expr) {
        if let ExprKind::Field { base, .. } = &place.kind {
            if let ExprKind::Name(n) = &base.kind {
                if matches!(self.member(n), Some(Member::Need { ty: Ty::Membrane(_), .. })) {
                    self.expr(place, None);
                    self.expr(value, None);
                    self.report(
                        diag("X0611", place.pos, "膜的字段要用 <~ 修改，不能用 set").hint("写成 `字段 <~ 值`，拆出时会自动复原"),
                    );
                    return;
                }
            }
        }
        let pt = self.expr(place, None);
        if let ExprKind::Index { base, .. } = &place.kind {
            if self.typed.types.get(&key(base)).cloned().is_some_and(|t| self.zonk(&t) == Ty::Bytes) {
                self.report(
                    diag("X0712", place.pos, "the contents of a Bytes value cannot be changed")
                        .hint("collect the bytes in a `List[U8]`, change that, then write `Bytes.of(list)`"),
                );
                self.check(value, &pt);
                return;
            }
        }
        let root = self.root(place);
        self.note_write(&root, place);
        self.immutable(&root, place.pos, "X0712", "修改");
        self.outer_change(&root, place.pos);
        let vt = self.check(value, &pt);
        if matches!(root, Root::Member { mutable: true, .. }) && self.body.strand_code {
            self.copy_check(value, &vt);
        }
    }

    fn copy_check(&mut self, value: &Expr, t: &Ty) {
        if is_copy_call(value) || matches!(self.root(value), Root::Member { .. }) {
            return;
        }
        let mut seen = HashSet::new();
        // `none`、不带数据的分支里没有要回收的内容。
        let empty = matches!(self.typed.refs.get(&key(value)), Some(Ref::None | Ref::Variant { .. }));
        if empty || !self.heap(t, &mut seen) {
            return;
        }
        self.report(
            diag("X0710", value.pos, "这个值在这次调用结束后就会被回收，存进线里要写 copy(...)")
                .hint("写成 `copy(值)`，把它复制进线的内存区（types.md 7.1）"),
        );
    }

    /// `wait 膜.字段 != 旧值 [within 时长]`（types.md 9.3）：值是新读到的；有时限时是 `Result[T, OverBudget]`。
    fn wait_field(&mut self, field: &'w Expr, old: &'w Expr, within: Option<&'w Expr>) -> Ty {
        let t = self.expr(field, None);
        let ft = self.zonk(&t);
        let on_membrane = match &field.kind {
            ExprKind::Field { base, .. } => {
                matches!(&base.kind, ExprKind::Name(n) if matches!(self.member(n), Some(Member::Need { ty: Ty::Membrane(_), .. })))
            }
            _ => false,
        };
        if !on_membrane {
            self.report(
                diag("X0615", field.pos, "`wait ... != ...` 的左边要是膜的一个字段")
                    .hint("例如 `wait ide.seq != last`；只有膜的字段会通知变化。别的条件写成循环：`while a == b { wait 50ms }`"),
            );
        } else if !matches!(ft, Ty::Unknown) && !self.scalar(&ft) {
            self.report(
                diag("X0615", field.pos, format!("只能等整数、小数、Bool 字段，`{ft}` 不行"))
                    .hint("记录可能只写了一半；让对方写完以后把一个序号字段加一，等那个序号"),
            );
        }
        self.check(old, &ft);
        if let Some(w) = within {
            self.check(w, &Ty::Duration);
            return Ty::res(ft, Ty::OverBudget);
        }
        ft
    }

    /// 整数、小数、`Bool`，以及底层是它们的区分类型。
    fn scalar(&mut self, t: &Ty) -> bool {
        match t {
            Ty::Bool | Ty::Int(_) | Ty::Float(_) => true,
            Ty::Adt(id, _) if self.adt_kind(id) == Some(DefKind::Distinct) => self.distinct_base(id).is_some_and(|b| self.scalar(&b)),
            _ => false,
        }
    }

    fn rev_assign(&mut self, place: &'w Expr, value: &'w Expr, pos: Pos) {
        self.effect_ctx(Eff::Rev, pos);
        if let ExprKind::Field { base, name } = &place.kind {
            self.handle_base(base);
            let bt = self.expr(base, None);
            if let Ty::Membrane(id) = self.zonk(&bt) {
                let found = self.cx.def(id.m, &id.name).and_then(|d| match self.cx.item(&d) {
                    ItemKind::Membrane(mb) => mb.fields.iter().find(|f| f.name.name == name.name).map(|f| (d.file, f)),
                    _ => None,
                });
                let Some((file, fl)) = found else {
                    self.report(diag("X0330", name.pos, format!("膜 `{}` 没有叫 `{}` 的字段", id.name, name.name)));
                    self.expr(value, None);
                    return;
                };
                if fl.access == Access::Read {
                    self.report(
                        diag("X0610", name.pos, format!("膜的字段 `{}` 是只读的（read），不能用 <~ 修改", name.name))
                            .hint("只能读取它；要修改，得由膜的提供方把字段改成 write"),
                    );
                }
                let ft = self.conv(file, &fl.ty, &[], false);
                self.typed.types.insert(key(place), ft.clone());
                self.check(value, &ft);
                return;
            }
        } else {
            self.expr(place, None);
        }
        // `e.pos.x <~ v`：膜字段里面的部分。
        let mut root = place;
        while let ExprKind::Field { base, .. } = &root.kind {
            root = base;
        }
        let inner = !std::ptr::eq(root, place)
            && matches!(&root.kind, ExprKind::Name(n) if matches!(self.member(n), Some(Member::Need { ty: Ty::Membrane(_), .. })));
        let hint = if inner {
            "<~ 一次写整个膜字段：先读出整个字段，改好再写回，例如 `e.pos <~ Vec2 { x: 1.0, y: e.pos.y }`"
        } else {
            "线自己的变量用 set 修改；<~ 只用于膜的字段，拆出时会自动复原"
        };
        self.report(diag("X0611", place.pos, "<~ 的目标要是膜的可写字段").hint(hint));
        self.expr(value, None);
    }

    // ------------------------------------------------------------ 效应

    fn effect_ctx(&mut self, eff: Eff, pos: Pos) {
        use Kind::*;
        let k = self.body.kind;
        let banned = match eff {
            Eff::Do => matches!(k, Draft | Lambda | Init | Migrate),
            Eff::Pay | Eff::Fire | Eff::Reweave => matches!(k, Weave | During | ActFwd | ActBwd | Draft | Lambda | Init | Migrate),
            Eff::Rev => !matches!(k, Weave | During),
        };
        let kw = match eff {
            Eff::Do => "do",
            Eff::Pay => "pay",
            Eff::Fire => "fire",
            Eff::Reweave => "reweave",
            Eff::Rev => "<~",
        };
        if banned {
            let place = match k {
                Weave => "织入体",
                During => "during 块",
                ActFwd | ActBwd => "act 的 forward / backward",
                Draft => "draft（草稿是只读的）",
                Lambda => "lambda",
                Init => "常量和字段的初始值",
                Migrate => "migrate",
                Fn => "函数",
                Tool => "工具",
                Apply => "apply",
                Test => "test",
            };
            let hint = match (eff, k) {
                (Eff::Rev, _) => "<~ 只能写在织入体和 during 里，拆出时自动复原",
                (_, Weave | During | ActFwd | ActBwd) => "这里的效应要能完整撤销；不可撤销的动作写到线的 fn 或 tool 里",
                _ => "把它移到函数或工具里",
            };
            self.report(diag("X0442", pos, format!("{place}里不能写 {kw}")).hint(hint));
            return;
        }
        // 换自己要记在这次调用上：同时进行的分支里分不清先后，撤销、静止时的动作又在调用结束以后才执行。
        // 换别的线还不能写在 `trial`、`hold`、`pay` 里，要连着调用的函数一起看，在 waits.rs 里查。
        if eff == Eff::Reweave {
            let place = if self.together.is_some() {
                Some("together 的各项")
            } else if self.implicit {
                Some("undo、compensate 后面的动作")
            } else if self.quiet {
                Some("after quiet 的动作")
            } else {
                None
            };
            if let Some(p) = place {
                self.report(diag("X0442", pos, format!("{p}里不能写 reweave")).hint("换线写在工具或函数里，单独一行"));
                return;
            }
        }
        if k == Test {
            return;
        }
        let missing = match eff {
            Eff::Pay => !self.body.pay,
            Eff::Fire => !self.body.fire,
            Eff::Reweave => !self.body.reweave,
            _ => false,
        };
        if missing {
            self.report(
                diag("X0441", pos, format!("用了 {kw}，签名却没写 uses {kw}"))
                    .hint(format!("在签名的返回类型后面加上 `uses {kw}`（几种都有就用逗号隔开，例如 `uses pay, fire`）")),
            );
        }
    }

    /// 换线的结果：`Result[Unit, upgrade.Refused]`（types.md 8.6）。
    fn refused(&self) -> Ty {
        match self.cx.w.std_mods.get("upgrade") {
            Some(&m) => Ty::res(Ty::Unit, Ty::Adt(TypeId { m, name: "Refused".into() }, Vec::new())),
            None => Ty::Unknown,
        }
    }

    /// `replace` 后面的键要是可选的接口依赖（types.md 8.7）。不是依赖的，名字解析已经报过 X0170。
    fn replace_key(&mut self, k: &Ident) {
        let Some(Member::Need { ty, optional, many }) = self.member(&k.name) else { return };
        let n = &k.name;
        if many {
            self.report(
                diag("X0444", k.pos, format!("`{n}` 可能有好几根线，不能按键换")).hint("写出要换的那根线的全名：同一个块里 `retire 全名`、`insert 路径`（types.md 8.8）"),
            );
            return;
        }
        if matches!(ty, Ty::Membrane(_)) {
            self.report(diag("X0444", k.pos, format!("`{n}` 是膜，不能换")).hint("能换的是提供接口的线：写接口依赖的键"));
        } else if !optional {
            self.report(
                diag("X0444", k.pos, format!("必需的依赖 `{n}` 不能在这里换：换的时候这根线自己也要停，等不到结果"))
                    .hint(format!("把 `need {n}` 改成 `optional`，用 `during {n} {{ ... }}` 使用它")),
            );
        }
    }

    /// `retire` 后面写成了依赖的键（types.md 8.8）：键指的是谁由装配决定，能拆的又只有自己插入的线，所以要写全名。
    fn retire_by_key(&mut self, x: &Expr) -> bool {
        let ExprKind::Name(n) = &x.kind else { return false };
        if self.local(n).is_some() || !matches!(self.member(n), Some(Member::Need { .. })) {
            return false;
        }
        self.report(
            diag("X0320", x.pos, format!("`retire` 后面要写线的全名（String），`{n}` 是依赖的键"))
                .hint("写成 `retire \"模块.线名\"`；能拆的只有这根线自己插入的，`upgrade.inserted()` 列得出来"),
        );
        true
    }

    fn effects(&mut self, sig: &Signature, wraps: Wraps, pos: Pos) {
        let l = sig.label.clone();
        if sig.reweave {
            self.effect_ctx(Eff::Reweave, pos);
        }
        if wraps.undo {
            if sig.act {
                self.report(diag("X0440", pos, format!("{l} 是 act，自带撤销，不用再写 undo")).hint("删掉 undo 部分，写成 `do 调用`"));
            } else if sig.pay || sig.fire || sig.reweave {
                self.report(diag("X0440", pos, format!("do ... undo 只能用于普通函数，{l} 带 {}", uses_text(sig))));
            }
            return;
        }
        if sig.act && !wraps.do_ && !self.implicit {
            self.report(
                diag("X0440", pos, format!("调用可撤销操作 {l} 要写 do"))
                    .hint("写成 `do 调用`，拆出时会自动撤销")
                    .fix(Fix { line: pos.line, col: pos.col, len: 0, replace: "do ".into() }),
            );
        }
        if wraps.do_ && !sig.act {
            self.report(
                diag("X0440", pos, format!("{l} 不是可撤销操作（act），不能直接写 do"))
                    .hint("普通函数需要撤销时，写成 `do 调用 undo 撤销动作`"),
            );
        }
        if sig.fire && !wraps.fire && !self.implicit {
            self.report(
                diag("X0411", pos, format!("{l} 是不可撤销的动作（uses fire），调用要写 fire ... compensate ..."))
                    .hint("写成 `fire 调用 compensate 补救动作`；确实没有补救办法就写 `compensate none`"),
            );
        }
        if wraps.fire && !sig.fire {
            self.report(diag("X0411", pos, format!("{l} 没有声明 uses fire，不能写 fire")));
        }
        if sig.pay && !wraps.pay && !self.implicit {
            self.report(
                diag("X0421", pos, format!("{l} 会花钱（uses pay），调用要写 pay ... within 预算"))
                    .hint("写成 `pay 调用 within 2000tok, 8s`"),
            );
        }
        if wraps.pay && !sig.pay {
            self.report(diag("X0421", pos, format!("{l} 没有声明 uses pay，不能写 pay")));
        }
    }

    fn within(&mut self, xs: &'w [Expr]) {
        let (mut tok, mut dur) = (false, false);
        for x in xs {
            let t = self.expr(x, None);
            match self.zonk(&t) {
                Ty::Tokens if tok => self.report(diag("X0422", x.pos, "预算里的 token 数写了两次")),
                Ty::Tokens => tok = true,
                Ty::Duration if dur => self.report(diag("X0422", x.pos, "预算里的时间写了两次")),
                Ty::Duration => dur = true,
                Ty::Unknown | Ty::Never => {}
                other => self.report(
                    diag("X0422", x.pos, format!("预算只能是 Tokens 或 Duration，这里是 {other}")).hint("例如 `within 2000tok, 8s`"),
                ),
            }
        }
    }

    fn pay_result(&mut self, t: &Ty) -> Ty {
        match self.zonk(t) {
            Ty::Res(v, e) => Ty::res(*v, union(vec![*e, Ty::OverBudget])),
            Ty::Unknown => Ty::Unknown,
            x => Ty::res(x, Ty::OverBudget),
        }
    }

    fn pay(&mut self, call: &'w Expr, within: &'w [Expr], pos: Pos, fire: bool) -> Ty {
        self.effect_ctx(Eff::Pay, pos);
        self.within(within);
        let t = match &call.kind {
            ExprKind::Call { .. } => self.call(call, None, Wraps { pay: true, fire, ..Wraps::default() }),
            _ => {
                self.report(diag("X0421", call.pos, "pay 后面要是一个 uses pay 函数的调用"));
                self.expr(call, None)
            }
        };
        self.pay_result(&t)
    }

    /// 返回 fire 的结果的类型（`?` 以后的）。`bound`：结果交给了 `const 名字 =`，不算没处理。
    fn fire(&mut self, action: &'w Expr, compensate: Option<&'w Expr>, bound: bool, after_quiet: bool, pos: Pos) -> Ty {
        self.effect_ctx(Eff::Fire, pos);
        let saved_quiet = std::mem::replace(&mut self.quiet, after_quiet);
        let (mut a, mut tried) = (action, None);
        if let ExprKind::Try { inner, context } = &a.kind {
            tried = Some(context.as_deref());
            a = inner;
        }
        let t = match &a.kind {
            ExprKind::Pay { call, within } => self.pay(call, within, a.pos, true),
            ExprKind::Call { .. } => self.call(a, None, Wraps { fire: true, ..Wraps::default() }),
            _ => {
                self.report(diag("X0411", a.pos, "fire 后面要是一个 uses fire 函数的调用"));
                self.expr(a, None)
            }
        };
        self.typed.types.insert(key(a), t.clone());
        self.quiet = saved_quiet;
        let it = match tried {
            Some(ctx) => self.apply_try(&t, ctx, action.pos),
            None => {
                if !bound {
                    self.unhandled(&t, action.pos);
                }
                t
            }
        };
        // `f()?` 没有经过 `expr`，它的类型要在这里记下：降级按它把结果留给 `compensate`。
        self.typed.types.insert(key(action), it.clone());
        if let Some(c) = compensate {
            self.push();
            self.bind("it", self.zonk(&it), false, "fire 的结果");
            let saved = self.implicit;
            self.implicit = true;
            self.expr(c, None);
            self.implicit = saved;
            self.pop();
        }
        self.zonk(&it)
    }

    // ------------------------------------------------------------ 线

    fn provide(&mut self, key: &'w Ident, value: &'w Expr) {
        if !matches!(value.kind, ExprKind::SelfRef) {
            self.expr(value, None);
            self.report(diag("X0450", value.pos, "provide 右边只能写 self").hint("provide 交出的是这根线本身"));
            return;
        }
        let Some(st) = &self.strand else { return };
        let (sname, sast) = (st.id.name.clone(), st.ast);
        let Some(Member::Give(Ty::Iface(iid))) = self.member(&key.name) else { return };
        let Some(d) = self.cx.def(iid.m, &iid.name) else { return };
        let ItemKind::Interface(iface) = self.cx.item(&d) else { return };
        let mut problems: Vec<String> = Vec::new();
        for im in &iface.members {
            let (name, want, is_act) = match &im.sig {
                ast::Sig::Fn(s) => (&s.name.name, self.fn_sig(d.file, s, &[]), false),
                ast::Sig::Act(a) => (&a.name.name, self.act_sig(d.file, a), true),
            };
            let got = sast.members.iter().position(|mm| match &mm.kind {
                MemberKind::Fn(fd) => !is_act && fd.sig.name.name == *name,
                MemberKind::Tool(t) => !is_act && t.name.name == *name,
                MemberKind::Act(a) => is_act && a.sig.name.name == *name,
                _ => false,
            });
            let Some(i) = got else {
                problems.push(format!("缺少 {} `{name}`", if is_act { "act" } else { "fn" }));
                continue;
            };
            self.typed.served.insert(crate::typed::key(&sast.members[i]));
            let have = self.member_sig(i);
            let show = |s: &Signature| s.params.iter().map(|(n, t)| format!("{n}: {t}")).collect::<Vec<_>>().join(", ");
            if want.params != have.params {
                problems.push(format!("`{name}` 的参数应该是 ({})，这里是 ({})", show(&want), show(&have)));
            }
            if want.ret != have.ret {
                problems.push(format!("`{name}` 应该返回 {}，这里返回 {}", want.ret, have.ret));
            }
            if (want.pay, want.fire, want.reweave) != (have.pay, have.fire, have.reweave) {
                problems.push(format!("`{name}` 应该{}，这里是{}", uses_text(&want), uses_text(&have)));
            }
            if want.commutes != have.commutes {
                problems.push(format!("`{name}` {}写 commutes", if want.commutes { "应该" } else { "不应该" }));
            }
        }
        if !problems.is_empty() {
            self.report(
                diag("X0450", value.pos, format!("线 `{sname}` 没有按接口 `{}` 实现：{}", iid.name, problems.join("；")))
                    .hint("线里的成员要和接口声明的名字、参数、返回类型、uses、commutes 完全一致"),
            );
        }
    }

    // ------------------------------------------------------------ 表达式

    /// 检查 `e` 能不能用在需要 `exp` 的地方。
    fn check(&mut self, e: &'w Expr, exp: &Ty) -> Ty {
        self.typed.want.insert(key(e), exp.clone());
        let t = self.expr(e, Some(exp));
        if self.inf.assign(&t, exp) {
            return t;
        }
        let (a, x) = (self.zonk(&t), self.zonk(exp));
        let mut dg = diag("X0320", e.pos, format!("这里需要 {x}，写的是 {a}"));
        if let Some(h) = self.mismatch_hint(&a, &x) {
            dg = dg.hint(h);
        }
        self.report(dg);
        x
    }

    /// 测试里调用返回 `Preview` 的工具得到的 `testing.Draft`（testing.md 3.3）。
    fn is_draft(&self, t: &Ty) -> bool {
        matches!(t, Ty::Adt(id, _) if id.name == "Draft" && self.cx.w.std_mods.get("testing") == Some(&id.m))
    }

    fn mismatch_hint(&mut self, a: &Ty, x: &Ty) -> Option<String> {
        if self.is_draft(a) {
            return Some(DRAFT_VALUE.to_string());
        }
        let distinct = |me: &mut Self, t: &Ty| match t {
            Ty::Adt(id, _) if me.adt_kind(id) == Some(DefKind::Distinct) => me.distinct_base(id).map(|b| (id.name.clone(), b)),
            _ => None,
        };
        if let Some((n, b)) = distinct(self, x) {
            if &b == a || (a.is_numeric() && b.is_numeric()) {
                return Some(format!("`{n}` 是区分类型，要包一层：`{n}(值)`"));
            }
        }
        if let Some((n, _)) = distinct(self, a) {
            return Some(format!("`{n}` 是区分类型，取出里面的值用 `.value`"));
        }
        Some(
            match (a, x) {
                (Ty::Int(_) | Ty::Float(_), Ty::Int(_) | Ty::Float(_)) => {
                    "数字类型之间不会自动转换：不丢信息用 widen(x)，可能装不下用 narrow[T](x)，小数取整用 round(x: ...)"
                }
                (Ty::Int(_) | Ty::Float(_), Ty::Duration) => "时间要带单位，例如 100ms、8s",
                (Ty::Int(_), Ty::Tokens) => "token 数要带单位，例如 2000tok",
                (Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Duration, Ty::Str) => "变成文字写 `\"\\{值}\"`；和别的文字接在一起，直接写进一个字符串：`\"一共 \\{n} 个\"`",
                (Ty::List(_), Ty::Str) => "列表接成文字用 `text.join(parts: xs, sep: \",\")`（`use std.text`），或者写 `\"\\{xs}\"`",
                (Ty::Bytes, Ty::Str) => "字节变成文字用 `text.decode(b)`（`use std.text`），不是 UTF-8 时得到 none",
                (Ty::Str, Ty::Bytes) => "文字变成字节写 `s.bytes()`",
                (Ty::Str, Ty::Char) => "一个字符用单引号：'a'",
                (Ty::Str, Ty::Int(_)) => "文字变成整数用 `text.parse_int(s)?`（`use std.text`）",
                (Ty::Str, Ty::Float(_)) => "文字变成小数用 `text.parse_float(s)?`（`use std.text`）",
                (Ty::Int(_) | Ty::Float(_), Ty::Bool) => "条件要写出比较，例如 `n != 0`",
                (Ty::Str | Ty::List(_) | Ty::Map(..), Ty::Bool) => "条件要写出判断，例如 `not x.is_empty()`",
                (Ty::Opt(_), Ty::Bool) => "有没有值写 `x.is_some()`；要用里面的值，写 match 或者 `const v = x else { ... }`",
                (Ty::Res(..), Ty::Bool) => "成功没有写 `r.is_ok()`；要用里面的值，用 ? 或 match",
                (Ty::Opt(_), _) => "这个值可能是 none：先用 else、match 或 ? 取出里面的值",
                (Ty::Res(..), _) => "这个值可能是错误：先用 ?、else 或 match 取出里面的值",
                (_, Ty::Res(..)) if !matches!(a, Ty::Res(..)) => "要返回成功的值，写成 ok(值)",
                (_, Ty::Opt(_)) => "要表示\"有值\"，写成 some(值)",
                _ => return None,
            }
            .to_string(),
        )
    }

    fn expr(&mut self, e: &'w Expr, exp: Option<&Ty>) -> Ty {
        let t = self.expr_inner(e, exp);
        let t = self.fit(t, e);
        self.typed.types.insert(key(e), t.clone());
        t
    }

    fn expr_inner(&mut self, e: &'w Expr, exp: Option<&Ty>) -> Ty {
        match &e.kind {
            ExprKind::Int(s) => self.lit_int(parse_int(s), s, exp, e.pos),
            ExprKind::Float(s) => self.lit_float(s, exp, e.pos),
            ExprKind::Qty { num, unit } => {
                if qty(num, unit).is_none() {
                    let most = if unit == "tok" { "9223372036854775807tok" } else { "2562047h，大约 292 年" };
                    self.report(diag("X0321", e.pos, format!("`{num}{unit}` 太大了（最多 {most}）")));
                }
                if unit == "tok" {
                    if num.contains('.') {
                        self.report(diag("X0321", e.pos, "token 数只能是整数"));
                    }
                    Ty::Tokens
                } else {
                    Ty::Duration
                }
            }
            ExprKind::Str(segs) => {
                for s in segs {
                    if let StrSeg::Interp(x) = s {
                        // 依赖整体写进插值只报 X0322。
                        self.handle_base(x);
                        let t = self.expr(x, None);
                        // 没有文本写法的值不能写进插值（types.md 3.2）。
                        let z = self.zonk(&t);
                        if matches!(z, Ty::Func(..) | Ty::Iface(_) | Ty::Membrane(_) | Ty::Strand(_) | Ty::Anon(_)) {
                            self.report(diag("X0322", x.pos, format!("{z} 不能写进插值")));
                        }
                    }
                }
                Ty::Str
            }
            ExprKind::Char(_) => Ty::Char,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Unit => Ty::Unit,
            ExprKind::SelfRef if self.migrating => {
                self.report(diag("X0414", e.pos, "migrate 里不能用 `self`").hint(MIGRATE_HINT));
                Ty::Unknown
            }
            ExprKind::SelfRef => match &self.strand {
                Some(s) => Ty::Strand(s.id.clone()),
                None => Ty::Unknown,
            },
            ExprKind::Name(n) => self.name(e, n, exp),
            ExprKind::Paren(x) => self.expr(x, exp),
            ExprKind::List(xs) => {
                let elem = match exp.map(|t| self.inf.shallow(t)) {
                    Some(Ty::List(x)) => *x,
                    _ => self.inf.fresh(),
                };
                let mut broken = false;
                for x in xs {
                    let t = self.check(x, &elem);
                    broken |= matches!(self.zonk(&t), Ty::Unknown);
                }
                // 元素已经报过错时，不再另报推断不出（X0323）。
                match self.zonk(&elem) {
                    Ty::Var(_) if broken => Ty::list(Ty::Unknown),
                    t => Ty::list(t),
                }
            }
            ExprKind::Record { ty, fields } => self.record(ty, fields, exp, e.pos),
            ExprKind::Lambda { params, body } => self.lambda(params, body, exp, e.pos),
            ExprKind::Match { scrutinee, arms } => self.match_(scrutinee, arms, exp, false, e.pos),
            ExprKind::Field { base, name } => self.field_expr(e, base, name, exp),
            ExprKind::Weave { strand: path, key } => match self.head(self.f, path, &[]) {
                // 不是线的，名字解析已经报过 X0470。
                Head::Def(m, d) if d.kind == DefKind::Strand => {
                    let id = TypeId { m, name: path.last().expect("线的路径至少有一段").name.clone() };
                    if let Some(key) = key {
                        self.weave_as(&id, key);
                    }
                    Ty::Handle(id)
                }
                _ => Ty::Unknown,
            },
            ExprKind::Call { .. } => self.call(e, exp, Wraps::default()),
            ExprKind::Index { base, args } => self.index(base, args),
            ExprKind::Try { inner, context } => {
                let t = self.expr(inner, None);
                self.apply_try(&t, context.as_deref(), e.pos)
            }
            ExprKind::Reweave(path) => {
                self.effect_ctx(Eff::Reweave, e.pos);
                self.check(path, &Ty::Str);
                self.refused()
            }
            ExprKind::Replace(deps) => {
                self.effect_ctx(Eff::Reweave, e.pos);
                for (k, path) in deps {
                    self.replace_key(k);
                    self.check(path, &Ty::Str);
                }
                self.refused()
            }
            ExprKind::Plug(ops) => {
                self.effect_ctx(Eff::Reweave, e.pos);
                for (op, x) in ops {
                    if *op == PlugOp::Retire && self.retire_by_key(x) {
                        continue;
                    }
                    self.check(x, &Ty::Str);
                }
                self.refused()
            }
            ExprKind::Unary { op, operand } => self.unary(*op, operand, exp, e.pos),
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs, exp, e.pos),
            ExprKind::Do(x) => {
                self.effect_ctx(Eff::Do, e.pos);
                match &x.kind {
                    ExprKind::Call { .. } => self.call(x, exp, Wraps { do_: true, ..Wraps::default() }),
                    _ => {
                        self.report(diag("X0440", x.pos, "do 后面要是一个 act 的调用"));
                        self.expr(x, None)
                    }
                }
            }
            ExprKind::Pay { call, within } => self.pay(call, within, e.pos, false),
            // `together` 的一项：结果进了整个块的值，不算没处理。
            ExprKind::Fire { action, compensate } => self.fire(action, compensate.as_deref(), true, false, e.pos),
            ExprKind::WaitField { field, old, within } => self.wait_field(field, old, within.as_deref()),
            ExprKind::Together(items) => {
                let saved = self.together;
                self.together = Some(self.scopes.len());
                let want = match exp.map(|t| self.zonk(t)) {
                    Some(Ty::Anon(fs)) => fs,
                    _ => Vec::new(),
                };
                let mut fields = Vec::new();
                for (id, x) in items {
                    let fe = want.iter().find(|(n, _)| *n == id.name).map(|(_, t)| t.clone());
                    let t = self.expr(x, fe.as_ref());
                    fields.push((id.name.clone(), t));
                }
                self.together = saved;
                Ty::Anon(fields.into_iter().map(|(n, t)| (n, self.zonk(&t))).collect())
            }
            ExprKind::TogetherFor { var, iter, limit, body } => {
                let it = self.expr(iter, None);
                let elem = match self.zonk(&it) {
                    Ty::List(x) => *x,
                    Ty::Unknown | Ty::Never => Ty::Unknown,
                    other => {
                        self.report(diag("X0320", iter.pos, format!("together for 只能遍历 List，这里是 {other}")));
                        Ty::Unknown
                    }
                };
                if let Some(l) = limit {
                    let lt = self.expr(l, None);
                    match self.zonk(&lt) {
                        Ty::Int(_) | Ty::Unknown => {}
                        other => self.report(diag("X0320", l.pos, format!("limit 要是整数，这里是 {other}"))),
                    }
                    if let Some(v) = self.const_int(l) {
                        if v <= 0 {
                            self.report(
                                diag("X0432", l.pos, format!("limit 是最多同时进行的项数，要是正数，这里是 {v}"))
                                    .hint("不限制就不写 limit"),
                            );
                        }
                    }
                }
                let saved = self.together;
                self.together = Some(self.scopes.len());
                self.push();
                self.bind(&var.name, elem, false, "循环变量");
                let want = match exp.map(|t| self.zonk(t)) {
                    Some(Ty::List(x)) => Some(*x),
                    _ => None,
                };
                let bt = self.expr(body, want.as_ref());
                self.pop();
                self.together = saved;
                Ty::list(self.zonk(&bt))
            }
        }
    }

    /// 写在源码里的整数（可以带负号）。
    fn const_int(&self, e: &Expr) -> Option<i128> {
        match &strip_paren(e).kind {
            ExprKind::Int(s) => parse_int(s),
            ExprKind::Unary { op: UnOp::Neg, operand } => self.const_int(operand).map(|v| -v),
            _ => None,
        }
    }

    fn lit_int(&mut self, v: Option<i128>, text: &str, exp: Option<&Ty>, pos: Pos) -> Ty {
        let k = match exp.map(|t| self.inf.shallow(t)) {
            Some(Ty::Int(k)) => k,
            Some(Ty::Float(_)) => return self.lit_float(text, exp, pos),
            Some(Ty::Unknown) => return Ty::Unknown,
            Some(v @ Ty::Var(_)) => {
                self.inf.unify(&v, &I64);
                IntK::I64
            }
            _ => IntK::I64,
        };
        let (lo, hi) = k.range();
        let fits = v.is_some_and(|v| v >= lo && v <= hi);
        if !fits {
            let shown = v.map(|v| v.to_string()).unwrap_or_else(|| text.to_string());
            let mut dg = diag("X0321", pos, format!("{shown} 装不下 {}（范围是 {lo} 到 {hi}）", k.name()));
            if v.is_some_and(|v| v < 0) && !k.signed() {
                dg = dg.hint("无符号整数不能是负数；需要负数就用有符号类型，例如 I64");
            } else {
                dg = dg.hint("换一个范围更大的类型");
            }
            self.report(dg);
        }
        Ty::Int(k)
    }

    fn lit_float(&mut self, text: &str, exp: Option<&Ty>, pos: Pos) -> Ty {
        let t = match exp.map(|t| self.inf.shallow(t)) {
            Some(Ty::Float(k)) => Ty::Float(k),
            Some(Ty::Int(k)) => {
                self.report(
                    diag("X0321", pos, format!("这里需要整数 {}，写的是小数", k.name()))
                        .hint("需要整数就写整数；要把小数变成整数，用 round(x: ...) 等取整函数"),
                );
                Ty::Int(k)
            }
            Some(Ty::Unknown) => Ty::Unknown,
            Some(v @ Ty::Var(_)) => {
                let f = Ty::Float(FloatK::F64);
                self.inf.unify(&v, &f);
                f
            }
            _ => Ty::Float(FloatK::F64),
        };
        let plain = text.replace('_', "");
        let (big, name, most) = match t {
            Ty::Float(FloatK::F32) => (plain.parse::<f32>().is_ok_and(f32::is_infinite), "F32", "3.4e38"),
            _ => (plain.parse::<f64>().is_ok_and(f64::is_infinite), "F64", "1.79e308"),
        };
        if big {
            self.report(diag("X0321", pos, format!("{text} 装不下 {name}（最大约 {most}）")));
        }
        t
    }

    /// `x.成员`、`x.字段` 左边的依赖名是合法的用法（types.md 9.1）。
    fn handle_base(&mut self, base: &Expr) {
        // `a.b` 也记下：测试里的 `h.键.成员(...)`（testing.md 3.2）。
        if matches!(base.kind, ExprKind::Name(_) | ExprKind::Field { .. }) {
            self.handles.insert(key(base));
        }
    }

    fn name(&mut self, e: &'w Expr, n: &str, exp: Option<&Ty>) -> Ty {
        let pos = e.pos;
        if let Some((_, l)) = self.local(n) {
            let ty = l.ty.clone();
            if let Some(k) = l.many.clone() {
                self.typed.many.insert(key(e), k);
                if !self.handles.contains(&key(e)) {
                    self.report(
                        diag("X0453", pos, format!("`{n}` 只能用来调用成员，不能当作值"))
                            .hint(format!("写成 `{n}.成员(...)`；循环做完它就不能用了，不能存起来、传给别处（types.md 9.6）")),
                    );
                    return Ty::Unknown;
                }
            }
            return ty;
        }
        if let Some(mb) = self.member(n) {
            if self.migrate_member(n, &mb, pos) {
                return Ty::Unknown;
            }
            self.typed.refs.insert(key(e), Ref::Member(n.to_string()));
            return match mb {
                Member::Need { many: true, ty, .. } => {
                    if !self.typed.many.contains_key(&key(e)) {
                        self.many_misuse(n, pos);
                        return Ty::Unknown;
                    }
                    ty
                }
                Member::Need { ty, optional, .. } => {
                    if optional && !self.during.iter().any(|d| d == n) {
                        self.report(
                            diag("X0451", pos, format!("可选依赖 `{n}` 只能在 `during {n} {{ }}` 里使用"))
                                .hint(format!("它可能不在；写成 `during {n} {{ ... }}`，依赖在时才执行")),
                        );
                    }
                    if !self.handles.contains(&key(e)) {
                        self.report(
                            diag("X0453", pos, format!("依赖 `{n}` 只能用来访问成员和字段，不能当作值"))
                                .hint(format!("写成 `{n}.成员(...)` 或 `{n}.字段`；依赖的句柄不能存起来、传给别处（types.md 9.1）")),
                        );
                        // 已经报过，不再因为类型不符另报一次。
                        return Ty::Unknown;
                    }
                    ty
                }
                Member::Give(_) => Ty::Unknown,
                Member::Keep(t) | Member::Var(t) => t,
                Member::Const(c) => self.strand_const(c),
                Member::Callable(_) => {
                    self.report(diag("X0331", pos, format!("`{n}` 是函数，不能当作值")).hint(format!("要调用它就写 `{n}(...)`")));
                    Ty::Unknown
                }
            };
        }
        if let Some(d) = self.cx.def(self.m, n) {
            self.typed.refs.insert(key(e), Ref::Const { file: d.file, item: d.item });
            return self.def_value(d, n, pos);
        }
        if n == "none" {
            self.typed.refs.insert(key(e), Ref::None);
            let inner = match exp.map(|t| self.inf.shallow(t)) {
                Some(Ty::Opt(x)) => *x,
                _ => self.inf.fresh(),
            };
            return Ty::opt(inner);
        }
        if prelude::is_value(n) {
            self.report(diag("X0331", pos, format!("`{n}` 是函数，不能当作值")).hint(format!("要调用它就写 `{n}(...)`")));
        }
        Ty::Unknown
    }

    fn def_value(&mut self, d: Def, n: &str, pos: Pos) -> Ty {
        match d.kind {
            DefKind::Const => match self.cx.item(&d) {
                ItemKind::Const(c) => self.const_ty(d.file, c, None),
                _ => Ty::Unknown,
            },
            DefKind::Fn | DefKind::Act => {
                self.report(diag("X0331", pos, format!("`{n}` 是函数，不能当作值")).hint(format!("要调用它就写 `{n}(...)`")));
                Ty::Unknown
            }
            // 类型写在了需要值的地方：名字解析已经报过。
            _ => Ty::Unknown,
        }
    }

    fn classify(&self, e: &Expr) -> PathK {
        match &e.kind {
            ExprKind::Name(n) => {
                if self.local(n).is_some() || self.member(n).is_some() {
                    return PathK::Value;
                }
                if let Some(d) = self.cx.def(self.m, n) {
                    return if d.kind.is_type() { PathK::Type(Head::Def(self.m, d), n.clone()) } else { PathK::ModDef };
                }
                match self.cx.uses[self.f].get(n) {
                    Some(m) => return PathK::Module(*m),
                    None => {}
                }
                if prelude::is_type(n) {
                    return PathK::Type(Head::Prelude(n.clone()), n.clone());
                }
                PathK::Value
            }
            ExprKind::Field { base, name } => match self.classify(base) {
                PathK::Module(m) => match self.cx.def(m, &name.name) {
                    Some(d) if d.kind.is_type() => PathK::Type(Head::Def(m, d), name.name.clone()),
                    Some(_) => PathK::ModDef,
                    None => PathK::Opaque,
                },
                _ => PathK::Value,
            },
            _ => PathK::Value,
        }
    }

    fn record(&mut self, ty: &'w [Ident], fields: &'w [(Ident, Expr)], exp: Option<&Ty>, pos: Pos) -> Ty {
        let gn = self.gen_names();
        let (m, d) = match self.head(self.f, ty, &gn) {
            Head::Def(m, d) if d.kind == DefKind::Record => (m, d),
            _ => {
                for (_, v) in fields {
                    self.expr(v, None);
                }
                return Ty::Unknown;
            }
        };
        let _ = d;
        let id = TypeId { m, name: ty.last().expect("类型路径至少有一段").name.clone() };
        let n = self.adt_generics(&id).len();
        let args: Vec<Ty> = (0..n).map(|_| self.inf.fresh()).collect();
        let me = Ty::Adt(id.clone(), args.clone());
        if let Some(x) = exp {
            self.inf.try_unify(&me, x);
        }
        let decl = self.record_fields(&id, &args).unwrap_or_default();
        let mut seen: Vec<&str> = Vec::new();
        for (fid, v) in fields {
            if seen.contains(&fid.name.as_str()) {
                self.report(diag("X0204", fid.pos, format!("字段 `{}` 写了两次", fid.name)));
                self.expr(v, None);
                continue;
            }
            seen.push(&fid.name);
            match decl.iter().find(|(n, _)| *n == fid.name) {
                Some((_, ft)) => {
                    let ft = ft.clone();
                    self.check(v, &ft);
                }
                None => {
                    self.expr(v, None);
                }
            }
        }
        let missing: Vec<&str> = decl.iter().filter(|(n, _)| !seen.contains(&n.as_str())).map(|(n, _)| n.as_str()).collect();
        if !missing.is_empty() {
            self.report(
                diag("X0204", pos, format!("记录 `{}` 缺少字段 {}", id.name, missing.iter().map(|m| format!("`{m}`")).collect::<Vec<_>>().join("、")))
                    .hint("记录的每个字段都要给出值"),
            );
        }
        self.zonk(&me)
    }

    fn lambda(&mut self, params: &'w [Ident], body: &'w Expr, exp: Option<&Ty>, pos: Pos) -> Ty {
        let want = exp.map(|t| self.zonk(t));
        let (ps, r) = match want {
            Some(Ty::Func(ps, r)) if ps.len() == params.len() => (ps, *r),
            Some(Ty::Func(ps, _)) => {
                self.report(diag("X0320", pos, format!("这里的 lambda 要有 {} 个参数，写了 {} 个", ps.len(), params.len())));
                return Ty::Unknown;
            }
            _ => {
                self.report(
                    diag("X0331", pos, "lambda 只能直接作为参数传给内置方法").hint("例如 `items.map(|x| x * 2)`；要复用就写成一个 fn"),
                );
                return Ty::Unknown;
            }
        };
        let saved = self.body.clone();
        let loops = self.loops;
        self.body = Body::new(Kind::Lambda, Ty::Unknown);
        self.loops = 0;
        self.push();
        for (p, t) in params.iter().zip(&ps) {
            self.bind(&p.name, t.clone(), false, "lambda 的参数");
        }
        self.check(body, &r);
        self.pop();
        self.body = saved;
        self.loops = loops;
        Ty::Func(ps.iter().map(|t| self.zonk(t)).collect(), Box::new(self.zonk(&r)))
    }

    fn field_expr(&mut self, e: &'w Expr, base: &'w Expr, name: &'w Ident, exp: Option<&Ty>) -> Ty {
        match self.classify(base) {
            PathK::Opaque => return Ty::Unknown,
            PathK::Module(m) => {
                return match self.cx.def(m, &name.name) {
                    Some(d) => {
                        self.typed.refs.insert(key(e), Ref::Const { file: d.file, item: d.item });
                        self.def_value(d, &name.name, name.pos)
                    }
                    None => Ty::Unknown,
                };
            }
            PathK::Type(head, tname) => {
                if let Head::Def(m, _) = &head {
                    self.typed.refs.insert(key(e), Ref::Variant { ty: TypeId { m: *m, name: tname.clone() }, name: name.name.clone() });
                }
                return self.type_member_value(head, &tname, name, exp);
            }
            PathK::ModDef | PathK::Value => {}
        }
        self.handle_base(base);
        let bt = self.expr(base, None);
        if let Ty::Handle(id) = self.zonk(&bt) {
            return self.handle_field(e, &id, name);
        }
        self.field(&bt, name)
    }

    /// 线 `id` 里叫 `n` 的工具或 `give` 键（测试里的句柄用，testing.md 3.2）。
    fn strand_part(&self, id: &TypeId, n: &str) -> Option<Part<'w>> {
        let d = self.cx.def(id.m, &id.name)?;
        let ItemKind::Strand(s) = self.cx.item(&d) else { return None };
        s.members.iter().find_map(|mm| match &mm.kind {
            MemberKind::Tool(t) if t.name.name == n => Some(Part::Tool(d.file, t)),
            MemberKind::Give(g) if g.key.name == n => Some(Part::Give(d.file, &g.iface)),
            _ => None,
        })
    }

    /// 线 `id` 的工具和 `give` 键的名字，用于提示。
    fn strand_parts(&self, id: &TypeId) -> Vec<String> {
        let Some(d) = self.cx.def(id.m, &id.name) else { return Vec::new() };
        let ItemKind::Strand(s) = self.cx.item(&d) else { return Vec::new() };
        s.members
            .iter()
            .filter_map(|mm| match &mm.kind {
                MemberKind::Tool(t) => Some(t.name.name.clone()),
                MemberKind::Give(g) => Some(g.key.name.clone()),
                _ => None,
            })
            .collect()
    }

    /// `weave 线 as 键`：换的是哪个 `give` 要没有疑问。
    fn weave_as(&mut self, id: &TypeId, key: &Ident) {
        let Some(d) = self.cx.def(id.m, &id.name) else { return };
        let ItemKind::Strand(s) = self.cx.item(&d) else { return };
        let gives: Vec<&str> =
            s.members.iter().filter_map(|m| if let MemberKind::Give(g) = &m.kind { Some(g.key.name.as_str()) } else { None }).collect();
        let why = match gives.as_slice() {
            [_] => return,
            [] => "没有 `give`".to_string(),
            many => format!("有 {} 个 `give`（{}）", many.len(), many.join("、")),
        };
        self.report(
            diag("X0470", key.pos, format!("`{}` {why}，不能用 `as` 换名字", id.name))
                .hint("`as` 给只有一个 `give` 的线换一个键名（testing.md 3.1）"),
        );
    }

    fn no_part(&mut self, id: &TypeId, name: &Ident) {
        let n = &name.name;
        let mut dg = diag("X0471", name.pos, format!("线 `{}` 没有叫 `{n}` 的工具或 give 键", id.name));
        if let Some(h) = suggest(n, &self.strand_parts(id)) {
            dg = dg.hint(format!("是不是想写 `{h}`？")).fix(rename_fix(name, &h));
        }
        self.report(dg);
    }

    /// `h.键`：只能接着调用接口的成员。
    fn handle_field(&mut self, e: &Expr, id: &TypeId, name: &Ident) -> Ty {
        let n = &name.name;
        match self.strand_part(id, n) {
            Some(Part::Give(file, r)) => {
                if self.handles.contains(&key(e)) {
                    return match self.head(file, &r.path, &[]) {
                        Head::Def(m, d) if d.kind == DefKind::Interface => {
                            Ty::Iface(TypeId { m, name: r.path.last().expect("接口路径至少有一段").name.clone() })
                        }
                        _ => Ty::Unknown,
                    };
                }
                self.report(
                    diag("X0471", name.pos, format!("`{n}` 是线 `{}` 提供的接口，不能当作值", id.name))
                        .hint(format!("写成 `.{n}.成员(...)`，调用它的成员（testing.md 3.2）")),
                );
            }
            Some(Part::Tool(..)) => {
                self.report(diag("X0471", name.pos, format!("`{n}` 是工具，要调用：写成 `.{n}(...)`")));
            }
            None => self.no_part(id, name),
        }
        Ty::Unknown
    }

    /// `类型.名字` 当作值：不带数据的分支。
    fn type_member_value(&mut self, head: Head, tname: &str, name: &Ident, exp: Option<&Ty>) -> Ty {
        let Head::Def(m, d) = head else {
            if let Head::Prelude(p) = &head {
                // 自己定义的类型由名字解析报告；预置的类型那边不查。
                self.report(if prelude_fn(p, &name.name) {
                    diag("X0331", name.pos, format!("`{p}.{}` 是函数，不能当作值", name.name)).hint(format!("要调用它就写 `{p}.{}(...)`", name.name))
                } else {
                    diag("X0330", name.pos, format!("`{p}` 上没有叫 `{}` 的值", name.name))
                });
            }
            return Ty::Unknown;
        };
        let id = TypeId { m, name: tname.to_string() };
        if d.kind == DefKind::Choice {
            let n = self.adt_generics(&id).len();
            let args: Vec<Ty> = (0..n).map(|_| self.inf.fresh()).collect();
            let me = Ty::Adt(id.clone(), args.clone());
            if let Some(x) = exp {
                self.inf.try_unify(&me, x);
            }
            match self.variants(&id, &args).unwrap_or_default().into_iter().find(|(v, _)| *v == name.name) {
                Some((_, None)) => return self.zonk(&me),
                Some((_, Some(_))) => {
                    self.report(
                        diag("X0331", name.pos, format!("分支 `{}` 带数据，要写成 `{tname}.{}(...)`", name.name, name.name)),
                    );
                    return Ty::Unknown;
                }
                None => {}
            }
        }
        if self.cx.methods.get(&id).is_some_and(|ms| ms.contains_key(&name.name)) {
            self.report(
                diag("X0331", name.pos, format!("`{tname}.{}` 是函数，不能当作值", name.name)).hint(format!("要调用它就写 `{tname}.{}(...)`", name.name)),
            );
        }
        Ty::Unknown
    }

    fn field(&mut self, bt: &Ty, name: &Ident) -> Ty {
        let t = self.zonk(bt);
        let n = name.name.as_str();
        let found: Result<Ty, Vec<String>> = match &t {
            Ty::Unknown | Ty::Var(_) | Ty::Never => return Ty::Unknown,
            Ty::Adt(id, args) => match self.adt_kind(id) {
                Some(DefKind::Record) => {
                    let fs = self.record_fields(id, args).unwrap_or_default();
                    match fs.iter().find(|(f, _)| f == n) {
                        Some((_, ft)) => Ok(ft.clone()),
                        None => Err(fs.into_iter().map(|(f, _)| f).collect()),
                    }
                }
                Some(DefKind::Distinct) => {
                    if n == "value" {
                        Ok(self.distinct_base(id).unwrap_or(Ty::Unknown))
                    } else {
                        Err(vec!["value".into()])
                    }
                }
                Some(DefKind::Choice) => {
                    self.report(
                        diag("X0330", name.pos, format!("选择 {t} 没有字段，要用 match 取出分支里的值"))
                            .hint("例如 `match x { circle(radius) => ... }`"),
                    );
                    return Ty::Unknown;
                }
                _ => return Ty::Unknown,
            },
            Ty::Anon(fs) => match fs.iter().find(|(f, _)| f == n) {
                Some((_, ft)) => Ok(ft.clone()),
                None => Err(fs.iter().map(|(f, _)| f.clone()).collect()),
            },
            Ty::Membrane(id) => {
                let fields: Vec<(String, FileId, &'w Type)> = match self.cx.def(id.m, &id.name) {
                    Some(d) => match self.cx.item(&d) {
                        ItemKind::Membrane(mb) => mb.fields.iter().map(|f| (f.name.name.clone(), d.file, &f.ty)).collect(),
                        _ => Vec::new(),
                    },
                    None => Vec::new(),
                };
                match fields.iter().find(|(f, _, _)| f == n) {
                    Some((_, file, ty)) => Ok(self.conv(*file, ty, &[], false)),
                    None => Err(fields.into_iter().map(|(f, _, _)| f).collect()),
                }
            }
            Ty::Strand(_) => match self.member(n) {
                Some(Member::Var(t) | Member::Keep(t)) => Ok(t),
                Some(Member::Const(c)) => Ok(self.strand_const(c)),
                _ => Err(self
                    .strand
                    .as_ref()
                    .map(|s| s.members.iter().filter(|(_, m)| matches!(m, Member::Var(_) | Member::Keep(_) | Member::Const(_))).map(|(k, _)| k.clone()).collect())
                    .unwrap_or_default()),
            },
            Ty::Iface(_) => {
                self.report(diag("X0330", name.pos, format!("接口的成员要调用，写成 `.{n}(...)`")));
                return Ty::Unknown;
            }
            _ => Err(Vec::new()),
        };
        match found {
            Ok(ft) => ft,
            Err(cands) => {
                let mut dg = diag("X0330", name.pos, format!("{t} 没有叫 `{n}` 的字段"));
                if let Some(h) = suggest(n, &cands) {
                    dg = dg.hint(format!("是不是想写 `{h}`？")).fix(rename_fix(name, &h));
                } else if builtin::names(&t).contains(&n) || matches!(&t, Ty::Adt(id, _) if self.cx.methods.get(id).is_some_and(|ms| ms.contains_key(n))) {
                    dg = dg.hint(format!("`{n}` 是方法，要写成 `{n}()`"));
                } else if let Some(b) = habits::member(&t, n, false) {
                    let fix = b.replace.map(|m| rename_fix(name, &format!("{m}()")));
                    dg = Diag { fix, ..dg.hint(b.hint) };
                }
                self.report(dg);
                Ty::Unknown
            }
        }
    }

    fn index(&mut self, base: &'w Expr, args: &'w [Expr]) -> Ty {
        let bt = self.expr(base, None);
        match self.zonk(&bt) {
            Ty::List(x) => {
                if args.len() == 1 {
                    self.check(&args[0], &I64);
                } else {
                    self.report(diag("X0331", base.pos, "列表的下标只能写一个"));
                }
                *x
            }
            Ty::Unknown | Ty::Never => {
                for a in args {
                    self.expr(a, None);
                }
                Ty::Unknown
            }
            Ty::Bytes => {
                if args.len() == 1 {
                    self.check(&args[0], &I64);
                } else {
                    self.report(diag("X0331", base.pos, "Bytes takes one index"));
                }
                Ty::Int(IntK::U8)
            }
            Ty::Map(..) => {
                self.report(diag("X0330", base.pos, "Map 不能用下标取值").hint("取值用 `m.get(键)`，它返回 Option；放进去用 `m.insert(key: 键, value: 值)`"));
                Ty::Unknown
            }
            other => {
                self.report(diag("X0330", base.pos, format!("{other} 不能用下标")));
                Ty::Unknown
            }
        }
    }

    fn apply_try(&mut self, t: &Ty, context: Option<&'w Expr>, pos: Pos) -> Ty {
        if let Some(c) = context {
            self.check(c, &Ty::Str);
        }
        match self.zonk(t) {
            Ty::Res(v, e) => {
                self.try_target(Some(&e), pos);
                *v
            }
            Ty::Opt(v) => {
                if context.is_some() {
                    self.report(diag("X0351", pos, "`? \"说明\"` 只能用于 Result").hint("Option 没有错误值，去掉说明，写成 `?`"));
                }
                self.try_target(None, pos);
                *v
            }
            Ty::Unknown | Ty::Var(_) => Ty::Unknown,
            Ty::Never => Ty::Never,
            other => {
                self.report(diag("X0351", pos, format!("`?` 只能用于 Option 或 Result，这里是 {other}")).hint("值一定存在时不用写 `?`"));
                Ty::Unknown
            }
        }
    }

    fn try_target(&mut self, err: Option<&Ty>, pos: Pos) {
        if matches!(self.body.kind, Kind::Test | Kind::Draft | Kind::Apply) {
            return;
        }
        if self.body.kind == Kind::Lambda {
            self.report(diag("X0352", pos, "lambda 里不能用 `?`").hint("先在 lambda 外面处理好错误，或者写成一个 fn"));
            return;
        }
        let ret = self.zonk(&self.body.ret);
        match (err, &ret) {
            (_, Ty::Unknown) => {}
            (Some(e), Ty::Res(_, f)) => {
                let f = (**f).clone();
                let missing: Vec<Ty> = e.members().into_iter().filter(|m| !self.inf.assign(m, &f)).collect();
                if !missing.is_empty() {
                    let ms = missing.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(" | ");
                    self.report(
                        diag("X0350", pos, format!("`?` 会传出 {ms}，但函数签名的错误类型只有 {f}"))
                            .hint(format!("在返回类型的错误部分加上它：`Result[..., {f} | {ms}]`；或者用 match / else 就地处理")),
                    );
                }
            }
            (None, Ty::Opt(_)) => {}
            (Some(_), Ty::Opt(_)) => {
                self.report(diag("X0352", pos, "函数返回 Option，不能用 `?` 传出 Result 的错误").hint("用 match 或 else 处理错误"));
            }
            (None, Ty::Res(..)) => {
                self.report(
                    diag("X0352", pos, "函数返回 Result，对 Option 用 `?` 传不出错误").hint("写成 `const x = 值 else { return err(...) }`"),
                );
            }
            (_, r) => {
                self.report(
                    diag("X0352", pos, format!("所在函数返回 {r}，接不住 `?` 传出的错误"))
                        .hint("把返回类型改成 Result[...] 或 Option[...]，或者用 match / else 就地处理"),
                );
            }
        }
    }

    fn unary(&mut self, op: UnOp, operand: &'w Expr, exp: Option<&Ty>, pos: Pos) -> Ty {
        match op {
            UnOp::Not => {
                self.check(operand, &Ty::Bool);
                Ty::Bool
            }
            UnOp::BitNot => {
                let t = self.expr(operand, exp);
                let z = self.zonk(&t);
                if !self.arith_ok(&z, BinOp::BitXor) {
                    let mut dg = diag("X0322", pos, format!("`~` cannot be applied to {z}"));
                    if z == Ty::Bool {
                        dg = dg.hint("write `not` for the opposite of a condition");
                    }
                    self.report(dg);
                    return Ty::Unknown;
                }
                z
            }
            UnOp::Neg => {
                let inner = strip_paren(operand);
                if let ExprKind::Int(s) = &inner.kind {
                    return self.lit_int(parse_int(s).map(|v| -v), &format!("-{s}"), exp, pos);
                }
                if let ExprKind::Float(s) = &inner.kind {
                    return self.lit_float(&format!("-{s}"), exp, pos);
                }
                let t = self.expr(operand, exp);
                let z = self.zonk(&t);
                let ok = match &z {
                    Ty::Int(k) => k.signed(),
                    Ty::Float(_) | Ty::Unknown | Ty::Never => true,
                    Ty::Adt(id, _) if self.adt_kind(id) == Some(DefKind::Distinct) => {
                        matches!(self.distinct_base(id), Some(Ty::Float(_))) || matches!(self.distinct_base(id), Some(Ty::Int(k)) if k.signed())
                    }
                    _ => false,
                };
                if !ok {
                    let mut dg = diag("X0322", pos, format!("前缀 - 不能用于 {z}"));
                    if matches!(z, Ty::Int(_)) {
                        dg = dg.hint("无符号整数不能取负；需要负数就用有符号类型，例如 I64");
                    }
                    self.report(dg);
                    return Ty::Unknown;
                }
                z
            }
        }
    }

    fn operands(&mut self, l: &'w Expr, r: &'w Expr, hint: Option<&Ty>) -> (Ty, Ty) {
        if is_lit(l) && !is_lit(r) {
            let rt = self.expr(r, hint);
            let lt = self.expr(l, Some(&rt));
            (lt, rt)
        } else {
            let lt = self.expr(l, hint);
            let rt = self.expr(r, Some(&lt));
            (lt, rt)
        }
    }

    fn same(&mut self, a: &Ty, b: &Ty, pos: Pos) -> bool {
        if self.inf.try_unify(a, b) {
            return true;
        }
        let (a, b) = (self.zonk(a), self.zonk(b));
        let mut dg = diag("X0322", pos, format!("运算两边的类型不同：{a} 和 {b}"));
        if a.is_numeric() && b.is_numeric() {
            dg = dg.hint("数字类型之间不会自动转换：先用 widen(x) 或 narrow[T](x) 换成同一种");
        } else if self.is_draft(&a) || self.is_draft(&b) {
            dg = dg.hint(DRAFT_VALUE);
        } else if let Some(h) = match (&a, &b) {
            (Ty::Str, _) => self.mismatch_hint(&b, &a),
            (_, Ty::Str) => self.mismatch_hint(&a, &b),
            (Ty::Opt(_) | Ty::Res(..), _) => self.mismatch_hint(&a, &b),
            _ => self.mismatch_hint(&b, &a),
        } {
            dg = dg.hint(h);
        }
        self.report(dg);
        false
    }

    fn arith_ok(&mut self, t: &Ty, op: BinOp) -> bool {
        match t {
            Ty::Int(_) | Ty::Unknown | Ty::Never => true,
            Ty::Float(_) => op != BinOp::Rem && !op.is_bit(),
            Ty::Duration | Ty::Tokens => matches!(op, BinOp::Add | BinOp::Sub),
            Ty::Adt(id, _) if self.adt_kind(id) == Some(DefKind::Distinct) => match self.distinct_base(id) {
                Some(b) if b.is_numeric() => self.arith_ok(&b, op),
                _ => false,
            },
            _ => false,
        }
    }

    fn binary(&mut self, op: BinOp, l: &'w Expr, r: &'w Expr, exp: Option<&Ty>, pos: Pos) -> Ty {
        use BinOp::*;
        match op {
            And | Or => {
                self.check(l, &Ty::Bool);
                self.check(r, &Ty::Bool);
                Ty::Bool
            }
            Range | RangeIncl => {
                self.operands(l, r, None);
                self.report(
                    diag("X0324", pos, "范围 a..b 只能写在 for ... in 后面").hint("for numbers, write a list or a `for` loop; for part of a list write `xs.slice(start: a, end: b)`"),
                );
                Ty::Unknown
            }
            Eq | Ne | Lt | Le | Gt | Ge => {
                let (lt, rt) = self.operands(l, r, None);
                if !self.same(&lt, &rt, pos) {
                    return Ty::Bool;
                }
                let ab = if matches!(op, Eq | Ne) { Ab::Eq } else { Ab::Order };
                if !self.has(&lt, ab) {
                    let z = self.zonk(&lt);
                    let what = if ab == Ab::Eq { "判断相等" } else { "比较大小" };
                    let mut dg = diag("X0322", pos, format!("{z} 不能{what}"));
                    if let Ty::Param(p) = &z {
                        let b = if ab == Ab::Eq { "Eq" } else { "Order" };
                        dg = dg.hint(format!("给泛型参数加上约束：`[{p}: {b}]`"));
                    }
                    self.report(dg);
                }
                Ty::Bool
            }
            Shl | Shr => self.shift(op, l, r, exp, pos),
            Add | Sub | Mul | Div | Rem | BitAnd | BitOr | BitXor => {
                let hint = exp.map(|t| self.zonk(t)).filter(|t| {
                    matches!(t, Ty::Int(_) | Ty::Float(_) | Ty::Duration | Ty::Tokens)
                        || matches!(t, Ty::Adt(id, _) if self.adt_kind(id) == Some(DefKind::Distinct))
                });
                let (lt, rt) = self.operands(l, r, hint.as_ref());
                if !self.same(&lt, &rt, pos) {
                    return Ty::Unknown;
                }
                let t = self.zonk(&lt);
                if !self.arith_ok(&t, op) {
                    let mut dg = diag("X0322", pos, format!("{t} 不能做 {} 运算", op.as_str()));
                    dg = match (&t, op) {
                        (Ty::Bool, BitAnd) => dg.hint("write `and` between two conditions"),
                        (Ty::Bool, BitOr) => dg.hint("write `or` between two conditions"),
                        (Ty::Bool, BitXor) => dg.hint("write `a != b` when exactly one of them is true"),
                        (Ty::Float(_), BitXor) => dg.hint("`^` works on the bits of integers; for a power write `math.pow(base: a, power: b)`"),
                        (_, BitAnd | BitOr | BitXor) => dg.hint("bit operations work on integers only"),
                        (Ty::Str, Add) => dg.hint("字符串用插值拼接：\"\\{a}\\{b}\""),
                        (Ty::Duration | Ty::Tokens, _) => dg.hint("量之间只能相加、相减"),
                        (Ty::Float(_), Rem) => dg.hint("% 只能用于整数"),
                        _ => dg,
                    };
                    self.report(dg);
                    return Ty::Unknown;
                }
                t
            }
        }
    }

    /// 移位：左边是要移的整数，右边是移几位，可以是任何整数类型。
    fn shift(&mut self, op: BinOp, l: &'w Expr, r: &'w Expr, exp: Option<&Ty>, pos: Pos) -> Ty {
        let hint = exp.map(|t| self.zonk(t)).filter(|t| matches!(t, Ty::Int(_)) || matches!(t, Ty::Adt(id, _) if self.adt_kind(id) == Some(DefKind::Distinct)));
        let lt = self.expr(l, hint.as_ref());
        let rt = self.expr(r, None);
        let (lz, rz) = (self.zonk(&lt), self.zonk(&rt));
        if !matches!(rz, Ty::Int(_) | Ty::Unknown | Ty::Never) {
            self.report(diag("X0322", r.pos, format!("the number of bits to shift must be an integer, this is {rz}")));
        }
        if !self.arith_ok(&lz, op) {
            self.report(diag("X0322", pos, format!("{lz} 不能做 {} 运算", op.as_str())).hint("bit operations work on integers only"));
            return Ty::Unknown;
        }
        let base = match &lz {
            Ty::Adt(id, _) => self.distinct_base(id).unwrap_or(Ty::Unknown),
            t => t.clone(),
        };
        if let (Ty::Int(k), Some(n)) = (base, self.const_int(r)) {
            if n < 0 || n >= i128::from(k.bits()) {
                self.report(
                    diag("X0321", r.pos, format!("cannot shift {} by {n} bits", k.name())).hint(format!("the number of bits must be from 0 to {}", k.bits() - 1)),
                );
            }
        }
        lz
    }

    // ------------------------------------------------------------ 调用

    fn type_arg(&mut self, e: &Expr) -> Ty {
        let gn = self.gen_names();
        match expr_type(e) {
            Some(t) => self.conv(self.f, &t, &gn, true),
            None => {
                self.report(diag("X0325", e.pos, "方括号里要写类型"));
                Ty::Unknown
            }
        }
    }

    fn call(&mut self, e: &'w Expr, exp: Option<&Ty>, wraps: Wraps) -> Ty {
        let t = self.call_inner(e, exp, wraps);
        self.typed.types.insert(key(e), t.clone());
        t
    }

    fn call_inner(&mut self, e: &'w Expr, exp: Option<&Ty>, wraps: Wraps) -> Ty {
        let ExprKind::Call { callee, args } = &e.kind else { return self.expr(e, exp) };
        let (callee, targs): (&'w Expr, Vec<Ty>) = match &callee.kind {
            ExprKind::Index { base, args: ta } if path_of(base).is_some() => {
                let mut ts = Vec::new();
                for a in ta {
                    ts.push(self.type_arg(a));
                }
                (base, ts)
            }
            _ => (callee, Vec::new()),
        };
        match self.callee(callee) {
            Target::Sig { sig, recv, who } => self.call_sig(sig, recv, who, &targs, args, exp, wraps, e),
            Target::Prelude(n) => {
                self.typed.calls.insert(key(e), Callee::Prelude(n.clone()));
                self.call_prelude(&n, &targs, args, exp, wraps, e.pos)
            }
            Target::Variant { id, name, fields, gens } => {
                self.typed.calls.insert(key(e), Callee::Variant { ty: id.clone(), name: name.clone() });
                if wraps.do_ || wraps.pay || wraps.fire {
                    self.report(diag("X0440", e.pos, format!("分支 `{name}` 不是 act，不能写 do / pay / fire")));
                }
                let map: HashMap<String, Ty> = gens.iter().map(|g| (g.clone(), self.inf.fresh())).collect();
                let me = Ty::Adt(id.clone(), gens.iter().map(|g| map[g].clone()).collect());
                if let Some(x) = exp {
                    self.inf.try_unify(&me, x);
                }
                match fields {
                    Some(fs) => {
                        let params: Vec<(String, Ty)> = fs.iter().map(|(n, t)| (n.clone(), t.subst(&map))).collect();
                        self.args(&params, args, &format!("分支 `{name}`"), e.pos, false);
                    }
                    None => {
                        self.report(diag("X0331", e.pos, format!("分支 `{name}` 不带数据，不用写括号")).hint(format!("写成 `{}.{name}`", id.name)));
                        for a in args {
                            self.expr(&a.value, None);
                        }
                    }
                }
                self.zonk(&me)
            }
            Target::Distinct(id) => {
                self.typed.calls.insert(key(e), Callee::Distinct(id.clone()));
                let base = self.distinct_base(&id).unwrap_or(Ty::Unknown);
                if let Some(a) = self.arg1(args, "value", &format!("`{}`", id.name), e.pos) {
                    self.check(a, &base);
                }
                Ty::Adt(id, Vec::new())
            }
            Target::Loose => {
                for a in args {
                    self.expr(&a.value, None);
                }
                Ty::Unknown
            }
        }
    }

    fn callee(&mut self, c: &'w Expr) -> Target<'w> {
        match &c.kind {
            ExprKind::Name(n) => {
                if self.local(n).is_some() {
                    self.report(diag("X0331", c.pos, format!("`{n}` 不是函数，不能调用")));
                    return Target::Loose;
                }
                if let Some(mb) = self.member(n) {
                    if self.migrate_member(n, &mb, c.pos) {
                        return Target::Loose;
                    }
                    return match mb {
                        Member::Callable(i) => Target::Sig { sig: self.member_sig(i), recv: None, who: Callee::Member(i) },
                        _ => {
                            self.report(diag("X0331", c.pos, format!("`{n}` 不是函数，不能调用")));
                            Target::Loose
                        }
                    };
                }
                if let Some(d) = self.cx.def(self.m, n) {
                    return self.def_callee(self.m, d, n, c.pos);
                }
                if prelude::is_value(n) {
                    return Target::Prelude(n.clone());
                }
                Target::Loose
            }
            ExprKind::Field { base, name } => match self.classify(base) {
                PathK::Opaque => Target::Loose,
                PathK::Module(m) => match self.cx.def(m, &name.name) {
                    Some(d) => self.def_callee(m, d, &name.name, name.pos),
                    None => Target::Loose,
                },
                PathK::Type(head, tname) => self.type_callee(head, &tname, name),
                PathK::ModDef | PathK::Value => {
                    self.handle_base(base);
                    let bt = self.expr(base, None);
                    self.method_callee(bt, base, name)
                }
            },
            _ => {
                let t = self.expr(c, None);
                if !matches!(self.zonk(&t), Ty::Unknown) {
                    self.report(diag("X0331", c.pos, "这里不能调用"));
                }
                Target::Loose
            }
        }
    }

    fn def_callee(&mut self, m: ModId, d: Def, n: &str, pos: Pos) -> Target<'w> {
        match (d.kind, self.cx.item(&d)) {
            (DefKind::Fn, ItemKind::Fn(fd)) => Target::Sig { sig: self.fn_sig(d.file, &fd.sig, &[]), recv: None, who: Callee::Item { file: d.file, item: d.item, targs: Vec::new() } },
            (DefKind::Act, ItemKind::Act(a)) => Target::Sig { sig: self.act_sig(d.file, &a.sig), recv: None, who: Callee::Item { file: d.file, item: d.item, targs: Vec::new() } },
            (DefKind::Distinct, _) => Target::Distinct(TypeId { m, name: n.to_string() }),
            (DefKind::Const, _) => {
                self.report(diag("X0331", pos, format!("`{n}` 是常量，不能调用")));
                Target::Loose
            }
            _ => Target::Loose,
        }
    }

    fn type_callee(&mut self, head: Head, tname: &str, name: &Ident) -> Target<'w> {
        match head {
            Head::Def(m, d) => {
                let id = TypeId { m, name: tname.to_string() };
                if d.kind == DefKind::Choice {
                    let gens = self.adt_generics(&id);
                    let params: Vec<Ty> = gens.iter().map(|g| Ty::Param(g.clone())).collect();
                    if let Some((_, fields)) = self.variants(&id, &params).unwrap_or_default().into_iter().find(|(v, _)| *v == name.name) {
                        return Target::Variant { id, name: name.name.clone(), fields, gens };
                    }
                }
                if let Some(&(f, i)) = self.cx.methods.get(&id).and_then(|ms| ms.get(&name.name)) {
                    if let Some(fd) = self.cx.fn_at(f, i) {
                        if matches!(fd.owner, Some(FnOwner::Type(_))) {
                            let mut sig = self.method_sig(f, fd);
                            sig.label = format!("`{tname}.{}`", name.name);
                            return Target::Sig { sig, recv: None, who: Callee::Item { file: f, item: i, targs: Vec::new() } };
                        }
                    }
                }
                Target::Loose
            }
            Head::Prelude(p) if prelude_fn(&p, &name.name) => Target::Prelude(format!("{p}.{}", name.name)),
            Head::Prelude(p) => {
                self.report(diag("X0330", name.pos, format!("`{p}` 上没有叫 `{}` 的函数", name.name)));
                Target::Loose
            }
            _ => Target::Loose,
        }
    }

    fn method_callee(&mut self, bt: Ty, base: &'w Expr, name: &Ident) -> Target<'w> {
        let t = self.zonk(&bt);
        let n = name.name.as_str();
        match &t {
            Ty::Unknown | Ty::Var(_) | Ty::Never => return Target::Loose,
            Ty::Handle(id) if !id.name.is_empty() => {
                match self.strand_part(id, n) {
                    Some(Part::Tool(file, tool)) => {
                        let mut sig = self.tool_sig(file, tool);
                        // 只出草稿，得到 `testing.Draft[T]`（testing.md 3.3）。
                        if let Ty::Preview(t) = self.zonk(&sig.ret) {
                            let Some(&m) = self.cx.w.std_mods.get("testing") else { return Target::Loose };
                            sig.ret = Ty::Adt(TypeId { m, name: "Draft".into() }, vec![*t]);
                        }
                        sig.label = format!("工具 `{n}`");
                        return Target::Sig { sig, recv: None, who: Callee::Tool { strand: id.clone(), name: n.to_string() } };
                    }
                    Some(Part::Give(..)) => {
                        self.report(
                            diag("X0471", name.pos, format!("`{n}` 是线 `{}` 提供的接口，不是工具", id.name))
                                .hint(format!("调用接口的成员：写成 `.{n}.成员(...)`")),
                        );
                    }
                    None => self.no_part(id, name),
                }
                return Target::Loose;
            }
            Ty::Adt(id, _) => {
                if let Some(&(f, i)) = self.cx.methods.get(id).and_then(|ms| ms.get(n)) {
                    if let Some(fd) = self.cx.fn_at(f, i) {
                        if matches!(fd.owner, Some(FnOwner::Receiver { .. })) {
                            return Target::Sig { sig: self.method_sig(f, fd), recv: Some((t.clone(), base)), who: Callee::Item { file: f, item: i, targs: Vec::new() } };
                        }
                        self.report(
                            diag("X0330", name.pos, format!("`{n}` 是 `{}` 上的函数，不是方法", id.name))
                                .hint(format!("写成 `{}.{n}(...)`", id.name)),
                        );
                        return Target::Loose;
                    }
                }
            }
            Ty::Iface(id) => {
                if let Some(mut sig) = self.iface_member(id, n) {
                    sig.label = format!("`{}.{n}`", id.name);
                    if sig.act && self.typed.many.contains_key(&key(base)) {
                        self.report(
                            diag("X0455", name.pos, format!("不能通过 many 的依赖调用 act `{n}`"))
                                .hint("撤销它的时候那根线可能已经拆掉了：接口里换成普通的 fn（types.md 9.6）"),
                        );
                        return Target::Loose;
                    }
                    return Target::Sig { sig, recv: None, who: Callee::Iface { iface: id.clone(), name: n.to_string() } };
                }
                let cands: Vec<String> = match self.cx.def(id.m, &id.name).map(|d| self.cx.item(&d)) {
                    Some(ItemKind::Interface(i)) => i
                        .members
                        .iter()
                        .map(|m| match &m.sig {
                            ast::Sig::Fn(s) => s.name.name.clone(),
                            ast::Sig::Act(a) => a.name.name.clone(),
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let mut dg = diag("X0330", name.pos, format!("接口 `{}` 没有叫 `{n}` 的成员", id.name));
                if let Some(h) = suggest(n, &cands) {
                    dg = dg.hint(format!("是不是想写 `{h}`？")).fix(rename_fix(name, &h));
                }
                self.report(dg);
                return Target::Loose;
            }
            Ty::Strand(_) => {
                if let Some(Member::Callable(i)) = self.member(n) {
                    return Target::Sig { sig: self.member_sig(i), recv: None, who: Callee::Member(i) };
                }
            }
            _ => {}
        }
        if let Some(tname) = builtin::in_x(&t, n) {
            // 用 X 写的：std/x/methods.x。
            let m = self.cx.w.std_mods.get(crate::stdlib::METHODS).copied();
            let at = m.and_then(|m| self.cx.methods.get(&TypeId { m, name: tname.into() })).and_then(|ms| ms.get(n).copied());
            if let Some((f, i, fd)) = at.and_then(|(f, i)| Some((f, i, self.cx.fn_at(f, i)?))) {
                return Target::Sig { sig: self.method_sig(f, fd), recv: Some((t.clone(), base)), who: Callee::Item { file: f, item: i, targs: Vec::new() } };
            }
        }
        if let Some(sig) = builtin::method(&t, n, self.cx.w.std_mods.get("collections").copied()) {
            return Target::Sig { sig, recv: Some((t.clone(), base)), who: Callee::Builtin(n.to_string()) };
        }
        let mut cands: Vec<String> = builtin::names(&t).iter().map(|s| s.to_string()).collect();
        if let Ty::Adt(id, _) = &t {
            if let Some(ms) = self.cx.methods.get(id) {
                cands.extend(ms.keys().cloned());
            }
        }
        let mut dg = diag("X0330", name.pos, format!("{t} 没有叫 `{n}` 的方法"));
        if let Some(b) = habits::member(&t, n, true) {
            let fix = b.replace.map(|m| rename_fix(name, &m));
            dg = Diag { fix, ..dg.hint(b.hint) };
        } else if let Some(h) = suggest(n, &cands) {
            dg = dg.hint(format!("是不是想写 `{h}`？")).fix(rename_fix(name, &h));
        } else if let Ty::Adt(id, args) = &t {
            if self.record_fields(id, args).unwrap_or_default().iter().any(|(f, _)| f == n) {
                dg = dg.hint(format!("`{n}` 是字段，不用加括号"));
            }
        }
        self.report(dg);
        Target::Loose
    }

    #[allow(clippy::too_many_arguments)]
    fn call_sig(&mut self, sig: Signature, recv: Option<(Ty, &'w Expr)>, who: Callee, targs: &[Ty], args: &'w [Arg], exp: Option<&Ty>, wraps: Wraps, e: &'w Expr) -> Ty {
        let pos = e.pos;
        self.effects(&sig, wraps, pos);
        let (map, params, ret, drecv, bounds) = self.inst(&sig);
        let who = match who {
            Callee::Item { file, item, .. } => Callee::Item { file, item, targs: sig.generics.iter().map(|(g, _)| map[g].clone()).collect() },
            other => other,
        };
        // `remove` 的参数只用来查找，不存进去。
        let mut stores = !matches!(&who, Callee::Builtin(n) if n == "remove");
        if let (Callee::Item { file, .. }, Some((Ty::List(x), _))) = (&who, &recv) {
            // `extend` 存进去的是列表里的各项，不是列表自己。
            if self.cx.w.std_mods.get(crate::stdlib::METHODS) == Some(&self.cx.w.files[*file].module) {
                let x = self.zonk(x);
                stores = self.heap(&x, &mut HashSet::new());
            }
        }
        if matches!(&who, Callee::Item { targs, .. } if !targs.is_empty()) {
            self.typed.sites.push(Site { from: self.owner, at: key(e), pos, call: true });
        }
        self.typed.calls.insert(key(e), who);
        if !targs.is_empty() {
            let own: Vec<&String> = sig.generics[sig.outer..].iter().map(|(n, _)| n).collect();
            if own.len() != targs.len() {
                self.report(diag("X0325", pos, format!("{} 有 {} 个类型参数，这里写了 {} 个", sig.label, own.len(), targs.len())));
            } else {
                for (g, t) in own.iter().zip(targs) {
                    let v = map[*g].clone();
                    self.inf.try_unify(&v, t);
                }
            }
        }
        let mut copy = false;
        if let Some((rt, rexpr)) = &recv {
            if let Some(dr) = &drecv {
                self.inf.try_unify(dr, rt);
            }
            if sig.recv_mut {
                let root = self.root(rexpr);
                self.note_write(&root, rexpr);
                self.immutable(&root, rexpr.pos, "X0711", &format!("调用会修改它的{}", sig.label));
                self.outer_change(&root, rexpr.pos);
                copy = stores && matches!(root, Root::Member { mutable: true, .. }) && self.body.strand_code;
            }
        }
        if let Some(x) = exp {
            self.inf.try_unify(&ret, x);
        }
        self.args(&params, args, &sig.label, pos, copy);
        for (t, bs) in &bounds {
            for b in bs {
                self.need_ab(t, b, pos, &sig.label);
            }
        }
        for (t, b) in &sig.req {
            self.need_ab(t, b, pos, &sig.label);
        }
        self.zonk(&ret)
    }

    fn need_ab(&mut self, t: &Ty, b: &str, pos: Pos, label: &str) {
        let (ab, what) = match b {
            "Eq" => (Ab::Eq, "判断相等"),
            "Order" => (Ab::Order, "比较大小"),
            "Hash" => (Ab::Hash, "哈希"),
            "Json" => (Ab::Json, "编码成 JSON"),
            builtin::ADD => {
                let z = self.zonk(t);
                if z.has_var() {
                    self.pending.push(Bound { ty: z, name: b.to_string(), pos, label: label.to_string(), gens: self.gens.clone() });
                } else if !self.arith_ok(&z, BinOp::Add) {
                    self.report(diag("X0360", pos, format!("{label} 要求类型能用 `+` 相加，{z} 不能")).hint(if z == Ty::Str { "把文字接起来用 `text.join`" } else { "先取出数字再加，例如 `xs.map(|x| x.amount).sum()`" }));
                }
                return;
            }
            _ => return,
        };
        let z = self.zonk(t);
        if z.has_var() {
            self.pending.push(Bound { ty: z, name: b.to_string(), pos, label: label.to_string(), gens: self.gens.clone() });
            return;
        }
        if self.has(&z, ab) {
            return;
        }
        let mut dg = diag("X0360", pos, format!("{label} 要求类型能{what}（{b}），{z} 不能"));
        let by = [("`sorted`", "sorted_by"), ("`min`", "min_by"), ("`max`", "max_by")].into_iter().find(|(m, _)| label.ends_with(m));
        if let Ty::Param(p) = &z {
            dg = dg.hint(format!("给泛型参数加上约束：`[{p}: {b}]`"));
        } else if let (Some((_, by)), Ty::Adt(..)) = (by, &z) {
            dg = dg.hint(format!("说明按什么比较，例如 `{by}(|x| x.字段)`"));
        } else if ab == Ab::Json {
            if let Some(why) = self.json_bad(&z, &mut Vec::new()) {
                dg = dg.hint(format!("{why}（编码规则见 agent.md 第 2 节）"));
            }
        }
        self.report(dg);
    }

    /// 调用时还没有推断出来的类型，现在应该都有了：补查约束。`Json` 约束的类型决定怎么编码，仍推断不出时报 X0323；
    /// 别的约束不影响含义，照旧放过。
    fn late_bounds(&mut self) {
        for b in std::mem::take(&mut self.pending) {
            let z = self.zonk(&b.ty);
            if !z.has_var() {
                self.gens = b.gens;
                self.need_ab(&z, &b.name, b.pos, &b.label);
            } else if b.name == "Json" && !self.diags.iter().any(|d| d.code == "X0323" && d.line == b.pos.line) {
                self.report(
                    diag("X0323", b.pos, format!("{} 要知道是什么类型，这里推断不出", b.label))
                        .hint("写出类型，例如 `const c: Config = json.decode(s)?`，或者 `json.decode[Config](s)`"),
                );
            }
        }
        self.gens.clear();
    }

    fn args(&mut self, params: &[(String, Ty)], args: &'w [Arg], label: &str, pos: Pos, copy: bool) {
        let mut used = vec![false; params.len()];
        for (k, a) in args.iter().enumerate() {
            let idx = match &a.name {
                Some(n) => params.iter().position(|(p, _)| *p == n.name),
                None if params.len() == 1 && args.len() == 1 => Some(0),
                // 参数多于一个却没写名字：语法分析已经报过 X0201，这里按顺序对应。
                None => (k < params.len()).then_some(k),
            };
            match idx {
                Some(i) if !used[i] => {
                    used[i] = true;
                    let pt = params[i].1.clone();
                    let at = self.check(&a.value, &pt);
                    if copy {
                        self.copy_check(&a.value, &at);
                    }
                }
                Some(i) => {
                    self.report(diag("X0203", a.value.pos, format!("参数 `{}` 写了两次", params[i].0)));
                    self.expr(&a.value, None);
                }
                None => {
                    let names: Vec<String> = params.iter().map(|(n, _)| n.clone()).collect();
                    let mut dg = match &a.name {
                        Some(n) => {
                            let mut d = diag("X0203", n.pos, format!("{label} 没有叫 `{}` 的参数", n.name));
                            if let Some(h) = suggest(&n.name, &names) {
                                d = d.hint(format!("是不是想写 `{h}`？")).fix(rename_fix(n, &h));
                            }
                            d
                        }
                        None => diag("X0203", a.value.pos, format!("{label} {}", if params.is_empty() { "不需要参数" } else { "多出了参数" })),
                    };
                    let all = if names.is_empty() { "删掉这个参数".to_string() } else { format!("参数有：{}", names.join("、")) };
                    dg = match dg.hint.take() {
                        Some(guess) => dg.hint(format!("{guess}{all}")),
                        None => dg.hint(all),
                    };
                    self.report(dg);
                    self.expr(&a.value, None);
                }
            }
        }
        let missing: Vec<&str> = params.iter().zip(&used).filter(|(_, u)| !**u).map(|((n, _), _)| n.as_str()).collect();
        if !missing.is_empty() {
            self.report(
                diag("X0202", pos, format!("调用 {label} 缺少参数 {}", missing.iter().map(|m| format!("`{m}`")).collect::<Vec<_>>().join("、")))
                    .hint("写成 `名字: 值`"),
            );
        }
    }

    /// 只有一个参数的预置函数、区分类型：取出那个参数。
    fn arg1(&mut self, args: &'w [Arg], pname: &str, label: &str, pos: Pos) -> Option<&'w Expr> {
        let Some(first) = args.first() else {
            self.report(diag("X0202", pos, format!("调用 {label} 缺少参数 `{pname}`")));
            return None;
        };
        for a in &args[1..] {
            self.report(diag("X0203", a.value.pos, format!("{label} 只有一个参数 `{pname}`")));
            self.expr(&a.value, None);
        }
        if let Some(n) = &first.name {
            if n.name != pname {
                self.report(diag("X0203", n.pos, format!("{label} 的参数叫 `{pname}`，不叫 `{}`", n.name)).fix(rename_fix(n, pname)));
            }
        }
        Some(&first.value)
    }

    #[allow(clippy::too_many_arguments)]
    fn call_prelude(&mut self, n: &str, targs: &[Ty], args: &'w [Arg], exp: Option<&Ty>, wraps: Wraps, pos: Pos) -> Ty {
        if wraps.do_ {
            self.report(diag("X0440", pos, format!("`{n}` 不是可撤销操作（act），不能写 do")));
        }
        if wraps.pay {
            self.report(diag("X0421", pos, format!("`{n}` 没有声明 uses pay，不能写 pay")));
        }
        if wraps.fire {
            self.report(diag("X0411", pos, format!("`{n}` 没有声明 uses fire，不能写 fire")));
        }
        let ez = exp.map(|t| self.zonk(t));
        let label = format!("`{n}`");
        match n {
            "some" => {
                let inner = match &ez {
                    Some(Ty::Opt(x)) => (**x).clone(),
                    _ => self.inf.fresh(),
                };
                if let Some(a) = self.arg1(args, "value", &label, pos) {
                    self.check(a, &inner);
                }
                Ty::opt(self.zonk(&inner))
            }
            "ok" | "err" => {
                let (t, e) = match &ez {
                    Some(Ty::Res(t, e)) => ((**t).clone(), (**e).clone()),
                    _ => (self.inf.fresh(), self.inf.fresh()),
                };
                if n == "ok" {
                    if let Some(a) = self.arg1(args, "value", &label, pos) {
                        self.check(a, &t);
                    }
                } else if let Some(a) = self.arg1(args, "error", &label, pos) {
                    let at = self.expr(a, Some(&e));
                    if !self.inf.assign(&at, &e) {
                        let (a2, e2) = (self.zonk(&at), self.zonk(&e));
                        self.report(
                            diag("X0320", a.pos, format!("这里的错误类型应该是 {e2}，写的是 {a2}"))
                                .hint(format!("在返回类型的错误部分加上 {a2}：`Result[..., {}]`", union(vec![e2.clone(), a2.clone()]))),
                        );
                    }
                }
                Ty::res(self.zonk(&t), self.zonk(&e))
            }
            "log" | "fail" => {
                if let Some(a) = self.arg1(args, if n == "log" { "text" } else { "reason" }, &label, pos) {
                    self.check(a, &Ty::Str);
                }
                if n == "log" {
                    Ty::Unit
                } else {
                    Ty::Never
                }
            }
            "copy" => match self.arg1(args, "value", &label, pos) {
                Some(a) => self.expr(a, exp),
                None => Ty::Unknown,
            },
            "widen" => {
                let target = targs.first().cloned().or(ez).filter(|t| t.is_numeric());
                let at = match self.arg1(args, "value", &label, pos) {
                    Some(a) => {
                        let t = self.expr(a, None);
                        self.zonk(&t)
                    }
                    None => Ty::Unknown,
                };
                let Some(t) = target else {
                    self.report(diag("X0323", pos, "widen 要知道换成什么类型").hint("写出目标类型，例如 `const x: I64 = widen(y)`"));
                    return Ty::Unknown;
                };
                if at.is_numeric() {
                    if !lossless(&at, &t) {
                        self.report(
                            diag("X0130", pos, format!("{at} 换成 {t} 可能丢失信息，不能用 widen"))
                                .hint(format!("改用 `narrow[{t}](x)`，装不下时它返回错误")),
                        );
                    }
                } else if at != Ty::Unknown {
                    self.report(diag("X0320", pos, format!("widen 只能转换数字，这里是 {at}")));
                }
                t
            }
            // 只留下目标类型装得下的低位，不会失败。
            "wrap" => {
                let target = targs.first().cloned().or(ez).filter(|t| matches!(t, Ty::Int(_)));
                if let Some(a) = self.arg1(args, "value", &label, pos) {
                    let t = self.expr(a, None);
                    let at = self.zonk(&t);
                    if !matches!(at, Ty::Int(_) | Ty::Unknown | Ty::Never) {
                        let mut dg = diag("X0320", a.pos, format!("`wrap` converts integers only, this is {at}"));
                        if matches!(at, Ty::Float(_)) {
                            dg = dg.hint("turn a decimal into an integer with `round(x: value)?`, `floor`, `ceil` or `trunc`");
                        }
                        self.report(dg);
                    }
                }
                match target {
                    Some(t) => t,
                    None => {
                        self.report(diag("X0323", pos, "`wrap` needs to know the target type").hint("write it, such as `wrap[U8](x)`"));
                        Ty::Unknown
                    }
                }
            }
            "narrow" => {
                let target = targs
                    .first()
                    .cloned()
                    .or_else(|| match &ez {
                        Some(Ty::Res(t, _)) => Some((**t).clone()),
                        _ => None,
                    })
                    .filter(|t| t.is_numeric());
                if let Some(a) = self.arg1(args, "value", &label, pos) {
                    let t = self.expr(a, None);
                    let at = self.zonk(&t);
                    if !at.is_numeric() && at != Ty::Unknown {
                        self.report(diag("X0320", a.pos, format!("narrow 只能转换数字，这里是 {at}")));
                    }
                }
                match target {
                    Some(t) => Ty::res(t, Ty::RangeErr),
                    None => {
                        self.report(diag("X0323", pos, "narrow 要知道换成什么类型").hint("写成 `narrow[U8](x)`"));
                        Ty::Unknown
                    }
                }
            }
            "round" | "floor" | "ceil" | "trunc" => {
                let target = targs
                    .first()
                    .cloned()
                    .or_else(|| match &ez {
                        Some(Ty::Res(t, _)) if matches!(**t, Ty::Int(_)) => Some((**t).clone()),
                        _ => None,
                    })
                    .unwrap_or(I64);
                if !matches!(target, Ty::Int(_) | Ty::Unknown) {
                    self.report(diag("X0320", pos, format!("取整的结果要是整数类型，这里是 {target}")));
                }
                if let Some(a) = self.arg1(args, "x", &label, pos) {
                    let t = self.expr(a, None);
                    match self.zonk(&t) {
                        Ty::Float(_) | Ty::Unknown => {}
                        Ty::Int(_) => self.report(diag("X0320", a.pos, "整数不用取整").hint("整数之间的转换用 widen 或 narrow")),
                        other => self.report(diag("X0320", a.pos, format!("取整只能用于小数，这里是 {other}"))),
                    }
                }
                Ty::res(target, Ty::RangeErr)
            }
            "Map.new" => {
                for a in args {
                    self.report(diag("X0203", a.value.pos, "Map.new 不需要参数"));
                    self.expr(&a.value, None);
                }
                match ez {
                    Some(Ty::Map(k, v)) => Ty::Map(k, v),
                    _ => Ty::Map(Box::new(self.inf.fresh()), Box::new(self.inf.fresh())),
                }
            }
            "Bytes.of" | "Bytes.join" => {
                let (pname, item) = if n == "Bytes.of" { ("items", Ty::Int(IntK::U8)) } else { ("parts", Ty::Bytes) };
                if let Some(a) = self.arg1(args, pname, &label, pos) {
                    self.check(a, &Ty::list(item));
                }
                Ty::Bytes
            }
            "none" => {
                self.report(diag("X0331", pos, "none 不用加括号"));
                Ty::Unknown
            }
            _ => {
                for a in args {
                    self.expr(&a.value, None);
                }
                Ty::Unknown
            }
        }
    }

    // ------------------------------------------------------------ match

    fn ctors(&mut self, t: &Ty) -> Option<Vec<(String, Vec<Ty>)>> {
        match self.zonk(t) {
            Ty::Bool => Some(vec![("true".into(), vec![]), ("false".into(), vec![])]),
            Ty::Opt(x) => Some(vec![("some".into(), vec![*x]), ("none".into(), vec![])]),
            Ty::Res(x, e) => Some(vec![("ok".into(), vec![*x]), ("err".into(), vec![*e])]),
            Ty::Union(ms) => {
                let (all, open) = self.union_ctors(&ms);
                let mut out: Vec<(String, Vec<Ty>)> = all.into_iter().map(|b| (b.key, b.data)).collect();
                if open {
                    // 字符串、记录这些没有分支的成员：只有 `_` 或者新名字接得住。
                    out.push(("_".into(), vec![]));
                }
                Some(out)
            }
            t if prelude_err(&t).is_some() => Some(vec![(prelude_err(&t)?.to_string(), vec![])]),
            Ty::Adt(id, args) if self.adt_kind(&id) == Some(DefKind::Choice) => Some(
                self.variants(&id, &args)?
                    .into_iter()
                    .map(|(n, fs)| (n, fs.unwrap_or_default().into_iter().map(|(_, t)| t).collect()))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// 并列的几个错误类型的全部分支，和有没有不是选择的成员。
    fn union_ctors(&mut self, ms: &[Ty]) -> (Vec<UnionCtor>, bool) {
        let mut out: Vec<UnionCtor> = Vec::new();
        let mut open = false;
        for m in ms {
            let choice = match m {
                Ty::Adt(id, _) if self.adt_kind(id) == Some(DefKind::Choice) => Some(id.clone()),
                _ => None,
            };
            if choice.is_none() && prelude_err(m).is_none() {
                open = true;
                continue;
            }
            // 别的模块的类型写成 `net.NetErr`。
            let shown = match &choice {
                Some(id) if !self.cx.w.modules[id.m].files.contains(&self.f) => {
                    let name = &self.cx.w.modules[id.m].name;
                    format!("{}.{}", name.rsplit('.').next().unwrap_or(name), id.name)
                }
                Some(id) => id.name.clone(),
                None => String::new(),
            };
            for (name, data) in self.ctors(m).unwrap_or_default() {
                out.push(UnionCtor { of: choice.clone(), key: name.clone(), full: format!("{shown}.{name}"), name, data });
            }
        }
        // 几个选择有同名的分支时，名字前面带上类型才分得清。
        let twice: Vec<bool> = out.iter().map(|b| out.iter().filter(|c| c.name == b.name).count() > 1).collect();
        for (b, twice) in out.iter_mut().zip(twice) {
            if twice {
                b.key = b.full.clone();
            }
        }
        (out, open)
    }

    /// 一个类型的值可以怎么分（exhaust.rs）。
    fn kinds(&mut self, t: &Ty) -> Kinds {
        if let Some(all) = self.ctors(t) {
            return Kinds::Ctors(all);
        }
        match self.zonk(t) {
            Ty::Int(k) => Kinds::Range(vec![k.range()], Unit::Int),
            Ty::Char => Kinds::Range(vec![(0, 0xd7ff), (0xe000, 0x10ffff)], Unit::Char),
            Ty::List(x) => Kinds::List(*x),
            Ty::Adt(id, args) => self.record_fields(&id, &args).map_or(Kinds::Open, |fs| Kinds::Record(id.name.clone(), fs)),
            _ => Kinds::Open,
        }
    }

    /// 前面的分支已经接住了这个分支（或者并列的其中一个）能匹配的全部值：它走不到（X0312）。
    fn unreachable(&mut self, rows: &[Pat], arm: &Arm, p: &Pat, ty: &Ty) {
        let parts: Vec<(Pos, &Pat)> = match (&arm.pat, p) {
            (Pattern::Or(a), Pat::Or(b)) => a.iter().map(Pattern::pos).zip(b).collect(),
            _ => vec![(arm.pat.pos(), p)],
        };
        let mut seen = rows.to_vec();
        for (pos, one) in parts {
            if exhaust::covered(&seen, one, ty, &mut |t| self.kinds(t)) {
                self.report(
                    diag("X0312", pos, "this branch can never run: the branches above already handle every value it matches")
                        .hint("remove it, or move it above the branch that is more general"),
                );
            } else {
                seen.push(one.clone());
            }
        }
    }

    fn match_(&mut self, scrutinee: &'w Expr, arms: &'w [Arm], exp: Option<&Ty>, stmt: bool, pos: Pos) -> Ty {
        let st = self.expr(scrutinee, None);
        let stz = self.zonk(&st);
        let mut rows = Vec::new();
        let mut result: Option<Ty> = if stmt { None } else { exp.cloned() };
        let known = !matches!(stz, Ty::Unknown | Ty::Never);
        let mut wrong = false;
        for arm in arms {
            self.push();
            let before = self.diags.len();
            let p = self.pattern(&arm.pat, &stz);
            // 写错的模式当作什么都接得住，再往下说“走不到”没有意义。
            wrong |= self.diags.len() > before;
            if known && !wrong {
                self.unreachable(&rows, arm, &p, &stz);
            }
            match &arm.guard {
                // 条件可能不成立：这个分支不算处理完了它匹配的值。
                Some(g) => {
                    self.check(g, &Ty::Bool);
                }
                None => rows.push(p),
            }
            match &arm.body {
                ArmBody::Expr(x) => {
                    if stmt {
                        let t = self.expr(x, None);
                        self.unhandled(&t, x.pos);
                    } else {
                        match result.clone() {
                            Some(r) => {
                                self.check(x, &r);
                            }
                            None => {
                                let t = self.expr(x, None);
                                if self.zonk(&t) != Ty::Never {
                                    result = Some(t);
                                }
                            }
                        }
                    }
                }
                ArmBody::Block(b) => {
                    self.block(b);
                    if !stmt && !Self::diverges(b) {
                        match result.clone() {
                            Some(r) => {
                                if !self.inf.assign(&Ty::Unit, &r) {
                                    let r = self.zonk(&r);
                                    self.report(
                                        diag("X0320", b.pos, format!("这个分支是一个块，没有值；需要 {r}"))
                                            .hint("块里用 return 返回，或者把分支写成一个表达式"),
                                    );
                                }
                            }
                            None => result = Some(Ty::Unit),
                        }
                    }
                }
            }
            self.pop();
        }
        if known {
            let w = exhaust::missing(&rows, &stz, &mut |t| self.kinds(t));
            if let Some(w) = w {
                self.report(
                    diag("X0310", pos, format!("match 没有处理 `{w}`"))
                        .hint(format!("加上一个分支 `{w} => ...`，或者用 `_ => ...` 兜底")),
                );
            }
        }
        if stmt {
            Ty::Unit
        } else {
            result.map(|t| self.zonk(&t)).unwrap_or(Ty::Never)
        }
    }

    fn pattern(&mut self, p: &'w Pattern, ty: &Ty) -> Pat {
        match p {
            Pattern::Wild(_) => Pat::Wild,
            Pattern::Lit(e) => {
                if let ExprKind::Bool(b) = &e.kind {
                    if !self.inf.try_unify(ty, &Ty::Bool) {
                        let t = self.zonk(ty);
                        self.report(diag("X0311", e.pos, format!("被匹配的值是 {t}，不能用 {b} 匹配")));
                    }
                    return Pat::Ctor(b.to_string(), Vec::new());
                }
                let t = self.expr(e, Some(ty));
                if !self.inf.assign(&t, ty) {
                    let (a, x) = (self.zonk(&t), self.zonk(ty));
                    self.report(diag("X0311", e.pos, format!("模式的类型是 {a}，被匹配的值是 {x}")));
                }
                match (self.zonk(ty), lit_value(e)) {
                    (Ty::Int(_), Some(v)) => Pat::Range(v, v, Unit::Int),
                    (Ty::Char, Some(v)) => Pat::Range(v, v, Unit::Char),
                    _ => Pat::Lit(lit_key(e)),
                }
            }
            Pattern::Range { lo, hi, incl } => {
                let unit = match self.zonk(ty) {
                    Ty::Int(_) => Unit::Int,
                    Ty::Char => Unit::Char,
                    Ty::Unknown => return Pat::Wild,
                    t => {
                        self.report(
                            diag("X0311", lo.pos, format!("a range pattern matches integers and characters, and this value is {t}"))
                                .hint("use a condition instead, such as `x if x >= 0.5 and x < 1.0 => ...`"),
                        );
                        return Pat::Wild;
                    }
                };
                for e in [lo, hi] {
                    let t = self.expr(e, Some(ty));
                    if !self.inf.assign(&t, ty) {
                        let (a, x) = (self.zonk(&t), self.zonk(ty));
                        self.report(diag("X0311", e.pos, format!("this end of the range is {a}, and the value is {x}")));
                        return Pat::Wild;
                    }
                }
                let (Some(a), Some(b)) = (lit_value(lo), lit_value(hi)) else { return Pat::Wild };
                let b = if *incl { b } else { b - 1 };
                if a > b {
                    self.report(diag("X0314", lo.pos, "this range is empty, so the pattern matches nothing").hint("write the smaller end first; `a..b` leaves out `b`, `a..=b` includes it"));
                    return Pat::Wild;
                }
                Pat::Range(a, b, unit)
            }
            Pattern::Record { ty: path, fields, rest } => self.record_pattern(path, fields, *rest, ty),
            Pattern::List { items, rest, pos } => {
                let tz = self.zonk(ty);
                let item = match &tz {
                    Ty::List(x) => (**x).clone(),
                    Ty::Unknown => Ty::Unknown,
                    t => {
                        self.report(diag("X0311", *pos, format!("a list pattern matches a List, and this value is {t}")));
                        Ty::Unknown
                    }
                };
                let mut all = Vec::new();
                for (k, p) in items.iter().enumerate() {
                    self.rest_name(rest, k, &tz);
                    all.push(self.pattern(p, &item));
                }
                self.rest_name(rest, items.len(), &tz);
                let back = rest.as_ref().map_or(Vec::new(), |(at, _)| all.split_off(*at));
                if item == Ty::Unknown {
                    return Pat::Wild;
                }
                Pat::List(all, back, rest.is_some())
            }
            Pattern::Or(ps) => {
                let mut out = Vec::new();
                let mut first: Option<Vec<Local>> = None;
                for p in ps {
                    self.push();
                    out.push(self.pattern(p, ty));
                    let got = self.scopes.pop().unwrap_or_default();
                    match &first {
                        None => first = Some(got),
                        Some(want) => self.same_names(want, &got, p.pos()),
                    }
                }
                self.scopes.last_mut().expect("至少有一层作用域").extend(first.unwrap_or_default());
                Pat::Or(out)
            }
            Pattern::Name { path, args } => {
                let last = path.last().expect("模式的名字至少有一段");
                let qual = &path[..path.len() - 1];
                let tz = self.zonk(ty);
                let qid = if qual.is_empty() {
                    None
                } else {
                    let gn = self.gen_names();
                    match self.head(self.f, qual, &gn) {
                        Head::Def(m, _) => Some(TypeId { m, name: qual.last().expect("非空").name.clone() }),
                        _ => None,
                    }
                };
                // 名字对得上的分支：几个错误类型并列时，可能不止一个选择有它。
                let same: Vec<UnionCtor> = match &tz {
                    Ty::Union(ms) => self.union_ctors(ms).0.into_iter().filter(|b| b.name == last.name && (qid.is_none() || b.of == qid)).collect(),
                    _ => Vec::new(),
                };
                let cs = self.ctors(&tz);
                let found = match &tz {
                    Ty::Union(_) => same.first().map(|b| (b.key.clone(), b.data.clone())),
                    _ => cs.as_ref().and_then(|cs| cs.iter().find(|(n, _)| *n == last.name).cloned()),
                };
                let alone = qual.is_empty() && args.is_none();
                let bind = alone && found.is_none() && !is_prelude_err(&last.name);
                self.typed.pats.insert(key(p), if bind { PatRef::Bind } else { PatRef::Ctor { qual: qid, name: last.name.clone() } });
                if !qual.is_empty() {
                    let gn = self.gen_names();
                    if let Head::Def(m, _) = self.head(self.f, qual, &gn) {
                        let qid = TypeId { m, name: qual.last().expect("刚检查过非空").name.clone() };
                        let ok = match &tz {
                            Ty::Adt(id, _) => *id == qid,
                            Ty::Union(ms) => ms.iter().any(|x| matches!(x, Ty::Adt(id, _) if *id == qid)),
                            Ty::Unknown => true,
                            _ => false,
                        };
                        if !ok {
                            self.report(diag("X0311", qual[0].pos, format!("被匹配的值是 {tz}，不是 {}", qid.name)));
                            for sp in args.iter().flatten() {
                                self.pattern(sp, &Ty::Unknown);
                            }
                            return Pat::Wild;
                        }
                    }
                }
                if qual.is_empty() && same.len() > 1 {
                    let names: Vec<String> = same.iter().map(|b| format!("`{}`", b.full)).collect();
                    self.report(diag("X0311", last.pos, format!("几种错误都有分支 `{}`，分不清是哪一个", last.name)).hint(format!("写成 {}", names.join(" 或者 "))));
                }
                match (found, args) {
                    (Some((n, payload)), Some(sub)) => {
                        if sub.len() != payload.len() {
                            self.report(
                                diag("X0311", last.pos, format!("分支 `{n}` 带 {} 个值，这里写了 {} 个", payload.len(), sub.len()))
                                    .hint("不需要的值写 `_`"),
                            );
                        }
                        let mut pats = Vec::new();
                        for (i, sp) in sub.iter().enumerate() {
                            let pt = payload.get(i).cloned().unwrap_or(Ty::Unknown);
                            pats.push(self.pattern(sp, &pt));
                        }
                        Pat::Ctor(n, pats)
                    }
                    (Some((n, payload)), None) => {
                        if !payload.is_empty() {
                            self.report(
                                diag("X0311", last.pos, format!("分支 `{n}` 带数据，要写成 `{n}(...)`")).hint(format!(
                                    "不需要里面的值就写 `{n}({})`",
                                    vec!["_"; payload.len()].join(", ")
                                )),
                            );
                        }
                        Pat::Ctor(n, vec![Pat::Wild; payload.len()])
                    }
                    (None, Some(sub)) => {
                        if tz != Ty::Unknown {
                            let names: Vec<String> = cs.unwrap_or_default().into_iter().map(|(n, _)| n).filter(|n| n != "_").collect();
                            let mut dg = diag("X0311", last.pos, format!("{tz} 没有叫 `{}` 的分支", last.name));
                            if let Some(h) = suggest(&last.name, &names) {
                                dg = dg.hint(format!("是不是想写 `{h}`？")).fix(rename_fix(last, &h));
                            } else if !names.is_empty() {
                                dg = dg.hint(format!("分支有：{}", names.join("、")));
                            }
                            self.report(dg);
                        }
                        for sp in sub {
                            self.pattern(sp, &Ty::Unknown);
                        }
                        Pat::Wild
                    }
                    (None, None) => {
                        if !bind {
                            if tz != Ty::Unknown {
                                self.report(diag("X0311", last.pos, format!("{tz} 没有叫 `{}` 的分支", last.name)));
                            }
                            return Pat::Wild;
                        }
                        self.typed.binds.insert(key(last), tz.clone());
                        self.bind(&last.name, tz, false, "匹配里的绑定");
                        Pat::Wild
                    }
                }
            }
        }
    }
}

impl<'w> Fx<'_, 'w> {
    /// `[first, ..rest]` 里的 `rest`：排在第 `k` 项前面时，绑定成一个列表。
    fn rest_name(&mut self, rest: &'w Option<(usize, Option<Ident>)>, k: usize, ty: &Ty) {
        if let Some((at, Some(id))) = rest {
            if *at == k {
                self.typed.binds.insert(key(id), ty.clone());
                self.bind(&id.name, ty.clone(), false, "匹配里的绑定");
            }
        }
    }

    /// 并列的各个模式要绑定同样的名字，类型也一样（X0313）。
    fn same_names(&mut self, want: &[Local], got: &[Local], pos: Pos) {
        let hint = "every side of `|` must bind the same names, with the same types; write `_` for a value the branch does not use";
        for w in want {
            match got.iter().find(|g| g.name == w.name) {
                None => self.report(diag("X0313", pos, format!("this side of `|` does not bind `{}`, and the first one does", w.name)).hint(hint)),
                Some(g) => {
                    if !self.inf.try_unify(&w.ty, &g.ty) {
                        let (a, b) = (self.zonk(&g.ty), self.zonk(&w.ty));
                        self.report(diag("X0313", pos, format!("`{}` is {a} on this side of `|`, and {b} on the first one", w.name)).hint(hint));
                    }
                }
            }
        }
        for g in got.iter().filter(|g| !want.iter().any(|w| w.name == g.name)) {
            self.report(diag("X0313", pos, format!("this side of `|` binds `{}`, and the first one does not", g.name)).hint(hint));
        }
    }

    /// `Point { x: 0, y, .. }`。
    fn record_pattern(&mut self, path: &'w [Ident], fields: &'w [(Ident, Pattern)], rest: bool, ty: &Ty) -> Pat {
        let (tz, gn) = (self.zonk(ty), self.gen_names());
        let all = match (&tz, self.head(self.f, path, &gn)) {
            (Ty::Adt(id, args), Head::Def(m, _)) if id.m == m && id.name == path.last().expect("非空").name => self.record_fields(id, args),
            // 不是记录的，名字解析已经报过。
            (Ty::Unknown, _) => None,
            (_, Head::Def(_, d)) if d.kind != DefKind::Record => None,
            _ => {
                let shown = path.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(".");
                self.report(diag("X0311", path[0].pos, format!("the value is {tz}, not {shown}")));
                None
            }
        };
        let Some(all) = all else {
            for (_, p) in fields {
                self.pattern(p, &Ty::Unknown);
            }
            return Pat::Wild;
        };
        let mut out: Vec<(String, Pat)> = all.iter().map(|(n, _)| (n.clone(), Pat::Wild)).collect();
        for (n, p) in fields {
            let at = all.iter().position(|(m, _)| *m == n.name);
            let got = self.pattern(p, &at.map_or(Ty::Unknown, |k| all[k].1.clone()));
            if let Some(k) = at {
                out[k].1 = got;
            }
        }
        let left: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).filter(|n| !fields.iter().any(|(f, _)| f.name == *n)).collect();
        if !rest && !left.is_empty() {
            self.report(
                diag("X0314", path[0].pos, format!("this pattern leaves out {}", left.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")))
                    .hint("add `..` at the end to ignore the other fields"),
            );
        }
        Pat::Record(path.last().expect("非空").name.clone(), out)
    }
}

/// 并列的错误类型里的一个分支。
struct UnionCtor {
    /// 属于哪个选择；预置的错误是 `None`。
    of: Option<TypeId>,
    name: String,
    /// 带类型的写法：`net.NetErr.closed`。
    full: String,
    /// 在这个并集里认它用的名字：没有重名时就是 `name`。
    key: String,
    data: Vec<Ty>,
}

type Member_ = ast::Member;

// ---------------------------------------------------------------- 降级用的查询

/// 降级（M3）用的查询：自己定义的类型的字段、分支，函数的签名。都在声明所在的文件里理解，不报错。
/// 只用于类型检查没有错误的程序。
pub struct Query<'c, 'w> {
    fx: Fx<'c, 'w>,
}

impl<'c, 'w> Query<'c, 'w> {
    pub fn new(cx: &'c Ctx<'w>) -> Query<'c, 'w> {
        Query { fx: Fx::blank(cx, 0) }
    }

    fn at(&mut self, f: FileId) -> &mut Fx<'c, 'w> {
        self.fx.f = f;
        self.fx.m = self.fx.cx.w.files[f].module;
        &mut self.fx
    }

    pub fn world(&self) -> &'w World {
        self.fx.cx.w
    }

    /// 模块 `m` 里叫 `name` 的声明。
    pub fn def(&self, m: ModId, name: &str) -> Option<Def> {
        self.fx.cx.def(m, name)
    }

    /// 声明的语法树。
    pub fn item(&self, d: &Def) -> &'w ItemKind {
        self.fx.cx.item(d)
    }

    pub fn kind(&self, id: &TypeId) -> Option<DefKind> {
        self.fx.adt_kind(id)
    }

    /// 记录的字段（已代入类型参数）。
    pub fn record_fields(&mut self, id: &TypeId, args: &[Ty]) -> Vec<(String, Ty)> {
        self.fx.record_fields(id, args).unwrap_or_default()
    }

    /// 选择的分支（已代入类型参数）：名字，以及带的数据（不带数据时为 `None`）。
    #[allow(clippy::type_complexity)]
    pub fn variants(&mut self, id: &TypeId, args: &[Ty]) -> Vec<(String, Option<Vec<(String, Ty)>>)> {
        self.fx.variants(id, args).unwrap_or_default()
    }

    /// 区分类型的底层类型。
    pub fn distinct_base(&mut self, id: &TypeId) -> Ty {
        self.fx.distinct_base(id).unwrap_or(Ty::Unknown)
    }

    /// 在文件 `f` 里理解类型的写法。`gens` 是可见的泛型参数。
    pub fn conv(&mut self, f: FileId, t: &Type, gens: &[String]) -> Ty {
        self.at(f).conv(f, t, gens, false)
    }

    /// 在文件 `f` 里理解 `need` / `give` 后面的接口或膜：`Ty::Iface` 或 `Ty::Membrane`。
    pub fn iface_ref(&mut self, f: FileId, r: &IfaceRef) -> Ty {
        self.at(f).iface_ty(r)
    }

    /// 模块顶层的 `fn` / `act`、类型上的函数、方法（第 `f` 个文件的第 `item` 项）的签名。
    pub fn item_sig(&mut self, f: FileId, item: usize) -> Signature {
        let w = self.fx.cx.w;
        let Some(ast) = &w.files[f].ast else { return Signature::default() };
        match &ast.items[item].kind {
            ItemKind::Fn(fd) => self.at(f).method_sig(f, fd),
            ItemKind::Act(a) => self.at(f).act_sig(f, &a.sig),
            _ => Signature::default(),
        }
    }

    /// 线里的 `fn` / `act` / `tool`（线声明在第 `f` 个文件）的签名。
    pub fn member_sig(&mut self, f: FileId, m: &MemberKind) -> Signature {
        let fx = self.at(f);
        match m {
            MemberKind::Fn(fd) => fx.fn_sig(f, &fd.sig, &[]),
            MemberKind::Act(a) => fx.act_sig(f, &a.sig),
            MemberKind::Tool(t) => fx.tool_sig(f, t),
            _ => Signature::default(),
        }
    }

    /// 接口的成员：名字和签名，按声明的顺序。
    pub fn iface_members(&mut self, id: &TypeId) -> Vec<(String, Signature)> {
        let Some(d) = self.fx.cx.def(id.m, &id.name) else { return Vec::new() };
        let ItemKind::Interface(i) = self.fx.cx.item(&d) else { return Vec::new() };
        let fx = self.at(d.file);
        i.members
            .iter()
            .map(|im| match &im.sig {
                ast::Sig::Fn(s) => (s.name.name.clone(), fx.fn_sig(d.file, s, &[])),
                ast::Sig::Act(a) => (a.name.name.clone(), fx.act_sig(d.file, a)),
            })
            .collect()
    }

    /// 模块常量（第 `f` 个文件的第 `item` 项）的类型。
    pub fn const_ty(&mut self, f: FileId, item: usize) -> Ty {
        let w = self.fx.cx.w;
        let Some(ast) = &w.files[f].ast else { return Ty::Unknown };
        match &ast.items[item].kind {
            ItemKind::Const(c) => self.fx.const_ty(f, c, None),
            _ => Ty::Unknown,
        }
    }
}

/// 预置类型上的函数：`Map.new()` 这些。
fn prelude_fn(ty: &str, name: &str) -> bool {
    matches!((ty, name), ("Map", "new") | ("Bytes", "of" | "join"))
}

#[cfg(test)]
mod tests {
    use crate::resolve::tests::codes;

    #[test]
    fn quantities() {
        use super::qty;
        assert_eq!(qty("1.5", "s"), Some(1_500_000_000));
        assert_eq!(qty("1_000", "tok"), Some(1000));
        assert_eq!(qty("0.3", "ns"), Some(0));
        assert_eq!(qty("2562047", "h"), Some(9_223_369_200_000_000_000));
        assert_eq!(qty("2562048", "h"), None);
        assert_eq!(qty(&"9".repeat(60), "tok"), None);
        assert_eq!(qty(&format!("1.{}", "3".repeat(60)), "h"), Some(4_800_000_000_000 - 1));
        assert_eq!(codes("too_long", "fn f() -> Bool {\n    const a = 9999999h\n    return a > 1s\n}\n"), ["X0321"]);
    }

    /// 几种错误并列时的 `match`（types.md 6.4）。
    #[test]
    fn errors_side_by_side() {
        let f = |errs: &str, arms: &str| {
            format!(
                "choice A {{\n    low\n    high(n: I64)\n}}\n\nchoice B {{\n    red\n    low(why: String)\n}}\n\n\
                 fn f(r: Result[I64, {errs}]) -> I64 {{\n    return match r {{\n        ok(n) => n\n{}    }}\n}}\n",
                arms.split(';').map(|a| format!("        err({}) => 0\n", a.trim())).collect::<String>()
            )
        };
        for (errs, arms) in [
            ("A | OverBudget", "low; high(_); OverBudget"),
            ("A | OverBudget | RangeErr", "RangeErr; low; OverBudget; high(_)"),
            ("OverBudget", "OverBudget"),
            ("A | B", "A.low; high(_); red; B.low(_)"),
            ("A | B", "red; _"),
            ("A | String", "low; _"),
        ] {
            assert_eq!(codes("errors_good", &f(errs, arms)), [] as [&str; 0], "{errs}: {arms}");
        }
        for (errs, arms, want) in [
            ("A | OverBudget", "low; high(_)", "X0310"),
            ("A | B", "A.low; high(_); red", "X0310"),
            ("A | B", "low; _", "X0311"),
            ("A | String", "low; high(_)", "X0310"),
            ("A | B", "OverBudget; _", "X0311"),
            ("A", "RangeErr; _", "X0311"),
        ] {
            assert_eq!(codes("errors_bad", &f(errs, arms)), [want], "{errs}: {arms}");
        }
    }

    /// 写错的限制（types.md 1.3）。
    #[test]
    fn limits_must_make_sense() {
        let f = |t: &str| format!("distinct Small = U8\n\nrecord R {{\n    a: {t}\n}}\n");
        for bad in [
            "I64 in 5..=1", "U8 in 300..=400", "U8 in -5..=-1", "U8 in 9..9", "I64 in 1.5..=2.5", "Bool len 1..=2", "String in 1..=2", "Map[String, I64] len 1..=2",
            "Duration in 1..=5", "F64 in 2.0..2.0", "F64 in 3..=2", "F64 in 0x1..=0x2", "Bytes len -3..=-1", "List[U8 in 9..=1]", "List[U8] in 1..=2", "Small len 1..=2",
            "Small in 256..=300",
        ] {
            assert_eq!(codes("limit_bad", &f(bad)), ["X0328"], "{bad}");
        }
        for good in [
            "I64 in 1..=1", "U8 in -5..=500", "I64 in 0x10..=0x20", "I64 in 0..=99999999999999999999999999999999999999999", "F64 in 1..=2", "F32 in -0.5..0.5",
            "String len 0..=0", "Bytes len -1..=3", "List[U8 in 0..=9] len 1..5", "Small in 1..=5",
        ] {
            assert_eq!(codes("limit_good", &f(good)), [] as [&str; 0], "{good}");
        }
    }

    /// 没写类型的常量，值不是字面量时也要知道类型。以前当成“不知道”，用错了不报，编译出来是坏的。
    #[test]
    fn constants_take_the_type_of_their_value() {
        let f = |value: &str, ret: &str| format!("const a = {value}\nconst b = 2\n\nfn f() -> {ret} {{\n    return a\n}}\n");
        let cases: &[(&str, &str, &[&str])] = &[
            ("[1.5]", "List[I64]", &["X0320"]),
            ("some(1)", "I64", &["X0320"]),
            ("1 + 2", "String", &["X0320"]),
            ("[1, b]", "List[I64]", &[]),
            ("b + b", "I64", &[]),
            ("-b", "F64", &["X0320"]),
            ("a", "I64", &["X0327"]),
            ("f()", "I64", &[]),
            ("1e400", "F64", &["X0321"]),
        ];
        for (i, (value, ret, want)) in cases.iter().enumerate() {
            assert_eq!(codes(&format!("const_{i}"), &f(value, ret)), *want, "{value}");
        }
        // 互相用到；线里的也一样。
        assert_eq!(codes("const_ring", "const a: I64 = b\nconst b = a + 1\n\nfn f() -> I64 {\n    return a\n}\n"), ["X0327", "X0327"]);
        let strand = |a: &str| format!("/// s\nstrand S @1 {{\n    const a = {a}\n    const b = a\n\n    fn f() -> I64 {{\n        return b\n    }}\n}}\n");
        assert_eq!(codes("const_strand", &strand("[1].len()")), [""; 0]);
        assert_eq!(codes("const_strand_text", &strand("[1]")), ["X0320"]);
        assert_eq!(codes("const_strand_ring", &strand("b")), ["X0327", "X0327"]);
    }

    /// 预置类型上没有的名字当作值用。以前不报错，编译出来是空的。
    #[test]
    fn unknown_values_on_prelude_types() {
        for (i, (value, code)) in [("I64.max", "X0330"), ("Tokens.t", "X0330"), ("Option.none", "X0330"), ("Map.new", "X0331"), ("Bytes.of", "X0331")].iter().enumerate() {
            let text = format!("fn f() -> I64 {{\n    return {value}\n}}\n");
            assert_eq!(codes(&format!("on_prelude_{i}"), &text), [*code], "{value}");
        }
    }

    /// 一层套一层、每层用两次的写法（size.rs）。以前要检查、编译几分钟到永远，或者编译出要占 1 TB 的值。
    #[test]
    fn doubling_every_layer_stops() {
        let layers = |n: usize, f: &dyn Fn(usize) -> String| (1..=n).map(f).collect::<String>();
        let two = |head: &str, body: &str, n: usize| {
            format!("{head}\n{}\nfn f(x: R{n}) -> I64 {{\n    return 1\n}}\n", layers(n, &|i| body.replace("NEW", &i.to_string()).replace("OLD", &(i - 1).to_string())))
        };
        let pair = "record P[A, B] {\n    a: A\n    b: B\n}\n\n";
        let record = "record RNEW {\n    a: ROLD\n    b: ROLD\n}\n\n";
        let choice = "choice RNEW {\n    a(x: ROLD)\n    b(x: ROLD)\n}\n\n";
        let texts = "record R0 {\n    a: String\n    b: String\n    c: String\n    d: String\n}\n";
        let calls = |step: &str, n: usize| {
            let gs = layers(n, &|i| format!("fn g{}[T](x: T) -> I64 {{\n    return g{i}(x: {step})\n}}\n\n", i - 1));
            format!("{pair}{gs}fn g{n}[T](x: T) -> I64 {{\n    return 1\n}}\n\nfn f() -> I64 {{\n    return g0(x: 1)\n}}\n")
        };
        let locals = |step: &str, n: usize| {
            let cs = layers(n, &|i| format!("    const a{i} = {}\n", step.replace("OLD", &format!("a{}", i - 1))));
            format!("{pair}fn f() -> I64 {{\n    const a0 = 1\n{cs}    const xs = [a{n}]\n    return xs.len()\n}}\n")
        };
        let consts = |n: usize| {
            let cs = layers(n, &|i| format!("const a{i} = a{} + a{}\n", i - 1, i - 1));
            format!("const a0 = 1\n{cs}\nfn f() -> I64 {{\n    return a{n}\n}}\n")
        };
        let grows = |arg: &str| format!("fn g[T](x: T, n: I64) -> I64 {{\n    if n == 0 {{\n        return 0\n    }}\n    return g(x: {arg}, n: n - 1)\n}}\n\nfn f() -> I64 {{\n    return g(x: 1, n: 3)\n}}\n");
        let field = |t: &str| format!("{texts}{pair}{}fn f(x: {t}) -> I64 {{\n    return 1\n}}\n", layers(10, &|i| record.replace("NEW", &i.to_string()).replace("OLD", &(i - 1).to_string())));
        let bad = [
            ("record", two("record R0 {\n    a: I64\n}\n", record, 40)),
            // 不占地方的，和只有分支翻倍的。
            ("record_unit", two("record R0 {\n    a: Unit\n}\n", record, 40)),
            ("choice", two("choice R0 {\n    a\n    b\n}\n", choice, 40)),
            ("bytes", two(texts, record, 11)),
            ("bytes_in_a_type", field("P[R10, I64]")),
            ("together", locals("together {\n        x: OLD\n        y: OLD\n    }", 40)),
            ("generic_record", locals("P { a: OLD, b: OLD }", 40)),
            ("list", locals("[OLD]", 60)),
            ("consts", consts(60)),
            ("chain", calls("P { a: x, b: x }", 40)),
            ("grows", grows("[x]")),
            ("unfolds", "record R[T] {\n    a: T\n    next: List[R[Option[T]]]\n}\n\nrecord Uses[T] {\n    a: List[R[T]]\n}\n\nrecord Plain {\n    a: R[I64]\n}\n".to_string()),
            ("unfolds_chain", format!("{pair}{}record R0[T] {{\n    a: T\n}}\n", layers(20, &|i| format!("record R{i}[T] {{\n    a: List[R{}[P[T, T]]]\n}}\n\n", i - 1)))),
            ("grows_both", grows("some(ok_of(x))").replace("fn g[", "fn ok_of[T](x: T) -> List[T] {\n    return [x]\n}\n\nfn g[")),
        ];
        for (name, text) in bad {
            assert_eq!(codes(&format!("doubling_{name}"), &text), ["X0329"], "{name}");
        }
        let good = [
            ("record", two("record R0 {\n    a: I64\n}\n", record, 11)),
            ("bytes", two(texts, record, 10)),
            ("bytes_in_a_type", field("List[R10]")),
            ("behind_lists", two("record R0 {\n    a: I64\n}\n", "record RNEW {\n    a: List[ROLD]\n    b: List[ROLD]\n}\n\n", 40)),
            ("together", locals("together {\n        x: OLD\n        y: OLD\n    }", 8)),
            ("generic_record", locals("P { a: OLD, b: OLD }", 8)),
            ("list", locals("[OLD]", 45)),
            ("consts", consts(14)),
            ("chain", calls("P { a: x, b: x }", 8)),
            ("same_type", grows("x")),
            ("unfolds", "record R[T] {\n    a: T\n    next: List[R[T]]\n    other: Map[String, R[I64]]\n}\n".to_string()),
        ];
        for (name, text) in good {
            assert_eq!(codes(&format!("doubling_ok_{name}"), &text), [""; 0], "{name}");
        }
        // 绕很大一圈放着自己的：每个都报一次。以前只找 100 层。
        let ring = layers(150, &|i| format!("record R{i} {{\n    a: R{}\n}}\n\n", i % 150 + 1));
        assert_eq!(codes("doubling_ring", &ring), ["X0326"; 150]);
    }

    /// 值里面直接放着自己的类型没有尽头。以前通过了检查，编译时栈溢出。
    #[test]
    fn types_that_hold_themselves() {
        let bad = [
            "record A {\n    b: Option[A]\n}\n",
            "choice Expr {\n    num(v: I64)\n    add(a: List[Expr], b: Expr)\n}\n",
            "record Box[T] {\n    v: T\n}\n\nrecord C {\n    c: Box[Box[C]]\n}\n",
            "record Deep[T] {\n    d: Result[Deep[List[T]], String]\n}\n\nrecord Uses {\n    d: Deep[I64]\n}\n",
            "distinct D = Option[D]\n",
        ];
        for (i, text) in bad.iter().enumerate() {
            assert_eq!(codes(&format!("endless_{i}"), text), ["X0326"], "{text}");
        }
        let pair = "record A {\n    b: Option[B]\n}\n\nrecord B {\n    a: A\n}\n";
        assert_eq!(codes("endless_pair", pair), ["X0326"; 2]);
        let good = "record Tree {\n    kids: List[Tree]\n    named: Map[String, Tree]\n    pair: Pair[Pair[I64]]\n}\n\nrecord Pair[T] {\n    a: T\n    b: Option[T]\n}\n";
        assert!(codes("endless_good", good).is_empty());
    }
}
