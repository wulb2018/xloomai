//! 一个文件里每个名字指的是什么。悬停、跳转、找引用、补全都从这里取。
//!
//! 按语法树走一遍，局部名字自己记作用域，值的类型用类型检查留下的结果（`x_sema::typed`）。
//! 代码可能正写到一半：查不到的名字跳过，不报错。

use std::collections::HashMap;

use x_sema::check::{Ctx, Query};
use x_sema::load::{FileId, ModId};
use x_sema::resolve::{file_uses, Def, DefKind};
use x_sema::ty::{is_prelude_err, Ty, TypeId};
use x_sema::typed::{key, PatRef};
use x_sema::{prelude, Program};
use x_syntax::ast::*;

/// 名字指的东西。声明按"文件、第几项、第几个成员"定位。
#[derive(Debug, Clone, PartialEq)]
pub enum Sym {
    Module(ModId),
    Item(FileId, usize),
    /// 线的成员。
    Member(FileId, usize, usize),
    IfaceMember(FileId, usize, usize),
    Field(FileId, usize, usize),
    Variant(FileId, usize, usize),
    MemField(FileId, usize, usize),
    /// 局部名字、参数、泛型参数、分支带的数据：声明的位置。
    Local(FileId, Pos),
    /// 内置方法：接收者的类型和名字。
    Builtin(Ty, String),
    Prelude(String),
    /// 没有单独声明的名字：`together` 的一项、`compensate` 里的 `it`、内置方法的参数。
    Part(String, Ty),
    /// 泛型参数的要求，例如 `T: Order`。
    Bound(String),
}

/// 源码里出现的一个名字。
#[derive(Debug, Clone)]
pub struct Occ {
    pub pos: Pos,
    pub len: u32,
    pub sym: Sym,
    /// 这里是声明。
    pub decl: bool,
}

#[derive(Debug, Clone)]
pub struct Local {
    pub name: String,
    pub pos: Pos,
    /// 声明的写法：`const`、`var`、`参数` 等。
    pub what: &'static str,
    pub ty: Ty,
}

/// 点号左边是什么。
#[derive(Debug, Clone)]
pub enum Base {
    Module(ModId),
    /// 自己定义的类型。
    Type(FileId, usize),
    PreludeType(String),
    /// 线自己：文件、第几项。
    Me(FileId, usize),
    Value(Ty),
}

/// 光标处要补全什么。
#[derive(Debug, Clone)]
pub enum Want {
    /// 一个值：局部名字、成员、函数、模块……
    Expr,
    Member(Base),
    Type,
    /// `模块.类型`；`need`、`give` 后面时为真，要的是接口或膜。
    TypeIn(ModId, bool),
    /// `need x: ` 后面的接口或膜。
    Iface,
    /// 记录字面量的字段；已经写了的不再列出。
    RecField { file: FileId, item: usize, given: Vec<String>, literal: bool },
    /// `use a.b.`：已经写出的几段。
    Use(Vec<String>),
    /// 匹配的分支。
    Pattern(Ty),
    /// `during`、`provide`、`reweave` 后面的依赖键。
    Key(Vec<String>),
    /// 泛型参数的要求。
    Bound,
    /// 正在起新名字，不补全。
    NewName,
}

/// 光标处的调用，用来提示参数。
#[derive(Debug, Clone)]
pub struct Call {
    pub callee: Sym,
    /// 已经写了名字的参数。
    pub given: Vec<String>,
    /// 光标在第几个参数，或者哪个名字的参数。
    pub at: usize,
    pub at_name: Option<String>,
}

/// 光标处的上下文：看得见的名字，以及外面的调用。
#[derive(Debug, Clone)]
pub struct Spot {
    pub want: Want,
    pub locals: Vec<Local>,
    pub generics: Vec<String>,
    /// 在哪根线里（第几项）。
    pub strand: Option<usize>,
    pub calls: Vec<Call>,
}

/// 补全时插在光标处的占位名字。
pub const MARK: &str = "zzxlspmark";

/// `compensate` 里的 `it`：没有声明的地方，看得见，但不能跳转。
const IT: &str = "result of fire";

fn marked(s: &str) -> bool {
    s.ends_with(MARK)
}

#[derive(Default)]
pub struct Index {
    pub occs: Vec<Occ>,
    pub locals: Vec<Local>,
    pub spot: Option<Spot>,
    pub nested_labels: Vec<(Pos, Pos)>,
}

impl Index {
    pub fn at(&self, p: Pos) -> Option<&Occ> {
        let hit = |o: &&Occ| o.pos.line == p.line && o.pos.col <= p.col && p.col <= o.pos.col + o.len;
        // 光标在两个名字之间（`a.b` 的点号两边）时，取光标右边的那个。
        self.occs.iter().filter(hit).max_by_key(|o| o.pos.col)
    }

    pub fn local(&self, p: Pos) -> Option<&Local> {
        self.locals.iter().find(|l| l.pos == p)
    }
}

pub fn index(p: &Program, f: FileId) -> Index {
    let cx = Ctx::new(&p.world, &p.tables);
    let mut w = Walk {
        p,
        q: Query::new(&cx),
        f,
        m: p.world.files[f].module,
        uses: file_uses(&p.world, f),
        scopes: vec![Vec::new()],
        labels: Vec::new(),
        or_again: false,
        generics: Vec::new(),
        strand: None,
        calls: Vec::new(),
        out: Index::default(),
    };
    if let Some(ast) = &p.world.files[f].ast {
        w.file(ast);
    }
    let mut out = w.out;
    out.occs.sort_by_key(|o| (o.pos.line, o.pos.col));
    out
}

struct Walk<'a, 'c> {
    p: &'a Program,
    q: Query<'c, 'a>,
    f: FileId,
    m: ModId,
    uses: HashMap<String, ModId>,
    scopes: Vec<Vec<Local>>,
    labels: Vec<Local>,
    /// 在并列模式的第二个和以后的里面。
    or_again: bool,
    generics: Vec<Ident>,
    /// 第几项，以及线的语法树。
    strand: Option<(usize, &'a Strand)>,
    calls: Vec<Call>,
    out: Index,
}

/// 线的成员的名字；`weave`、`during`、`migrate` 没有。
pub fn member_name(k: &MemberKind) -> Option<&Ident> {
    Some(match k {
        MemberKind::Need(n) => &n.key,
        MemberKind::Give(g) => &g.key,
        MemberKind::Keep(k) => &k.name,
        MemberKind::Var(v) => &v.name,
        MemberKind::Const(c) => &c.name,
        MemberKind::Fn(d) => &d.sig.name,
        MemberKind::Act(a) => &a.sig.name,
        MemberKind::Tool(t) => &t.name,
        MemberKind::Weave(_) | MemberKind::During(_) | MemberKind::Migrate(_) => return None,
    })
}

pub fn item_name(k: &ItemKind) -> Option<&Ident> {
    Some(match k {
        ItemKind::Strand(s) => &s.name,
        ItemKind::Interface(i) => &i.name,
        ItemKind::Record(r) => &r.name,
        ItemKind::Choice(c) => &c.name,
        ItemKind::Distinct(d) => &d.name,
        ItemKind::Membrane(m) => &m.name,
        ItemKind::Fn(d) => &d.sig.name,
        ItemKind::Act(a) => &a.sig.name,
        ItemKind::Const(c) => &c.name,
        ItemKind::Test(_) => return None,
    })
}

pub fn sig_name(s: &Sig) -> &Ident {
    match s {
        Sig::Fn(s) => &s.name,
        Sig::Act(s) => &s.name,
    }
}

/// 声明的参数；不是函数、分支时为 `None`。
pub fn params<'a>(p: &'a Program, s: &Sym) -> Option<(FileId, &'a [Param])> {
    let item = |f: FileId, i: usize| p.world.files.get(f)?.ast.as_ref()?.items.get(i).map(|x| &x.kind);
    Some(match *s {
        Sym::Item(f, i) => match item(f, i)? {
            ItemKind::Fn(d) => (f, d.sig.params.as_slice()),
            ItemKind::Act(a) => (f, a.sig.params.as_slice()),
            _ => return None,
        },
        Sym::Member(f, i, k) => match item(f, i)? {
            ItemKind::Strand(s) => match &s.members.get(k)?.kind {
                MemberKind::Fn(d) => (f, d.sig.params.as_slice()),
                MemberKind::Act(a) => (f, a.sig.params.as_slice()),
                MemberKind::Tool(t) => (f, t.params.as_slice()),
                _ => return None,
            },
            _ => return None,
        },
        Sym::IfaceMember(f, i, k) => match item(f, i)? {
            ItemKind::Interface(x) => match &x.members.get(k)?.sig {
                Sig::Fn(s) => (f, s.params.as_slice()),
                Sig::Act(s) => (f, s.params.as_slice()),
            },
            _ => return None,
        },
        Sym::Variant(f, i, k) => match item(f, i)? {
            ItemKind::Choice(c) => (f, c.variants.get(k)?.fields.as_deref()?),
            _ => return None,
        },
        _ => return None,
    })
}

/// 名字说的是哪个接口，以及它的第几个成员。`need`、`give` 的键算作后面写的那个接口。
pub fn iface_of(p: &Program, s: &Sym) -> Option<(Sym, Option<usize>)> {
    let item = |f: FileId, i: usize| p.world.files.get(f)?.ast.as_ref()?.items.get(i).map(|x| &x.kind);
    match *s {
        Sym::Item(f, i) => matches!(item(f, i)?, ItemKind::Interface(_)).then(|| (s.clone(), None)),
        Sym::IfaceMember(f, i, k) => Some((Sym::Item(f, i), Some(k))),
        Sym::Member(f, i, k) => {
            let ItemKind::Strand(x) = item(f, i)? else { return None };
            let r = match &x.members.get(k)?.kind {
                MemberKind::Need(n) => &n.iface,
                MemberKind::Give(g) => &g.iface,
                _ => return None,
            };
            iface_of(p, &named(&index(p, f), r)?)
        }
        _ => None,
    }
}

/// 提供接口 `iface` 的各根线。写了 `member` 时，换成线里实现这个成员的 `fn`、`tool` 或 `act`。
pub fn providers(p: &Program, iface: &Sym, member: Option<usize>) -> Vec<Sym> {
    let want = member.and_then(|k| {
        let Sym::Item(f, i) = *iface else { return None };
        match &p.world.files[f].ast.as_ref()?.items.get(i)?.kind {
            ItemKind::Interface(x) => Some(&x.members.get(k)?.sig),
            _ => None,
        }
    });
    let mut out = Vec::new();
    for (f, file) in p.world.files.iter().enumerate() {
        let mut ix = None;
        for (i, it) in file.ast.iter().flat_map(|a| a.items.iter().enumerate()) {
            let ItemKind::Strand(s) = &it.kind else { continue };
            let gives = s.members.iter().any(|m| match &m.kind {
                MemberKind::Give(g) => named(ix.get_or_insert_with(|| index(p, f)), &g.iface).as_ref() == Some(iface),
                _ => false,
            });
            if !gives {
                continue;
            }
            match want {
                None => out.push(Sym::Item(f, i)),
                Some(sig) => out.extend(s.members.iter().position(|m| implements(&m.kind, sig)).map(|k| Sym::Member(f, i, k))),
            }
        }
    }
    out
}

/// 写出来的接口名字指的东西。
fn named(ix: &Index, r: &IfaceRef) -> Option<Sym> {
    let pos = r.path.last()?.pos;
    ix.occs.iter().find(|o| o.pos == pos).map(|o| o.sym.clone())
}

/// 线的成员是不是接口成员的实现（spec/types.md 9.2）。写法对不对不管，那是诊断的事。
fn implements(k: &MemberKind, sig: &Sig) -> bool {
    match (k, sig) {
        (MemberKind::Fn(d), Sig::Fn(s)) => d.sig.name.name == s.name.name,
        (MemberKind::Tool(t), Sig::Fn(s)) => t.name.name == s.name.name,
        (MemberKind::Act(a), Sig::Act(s)) => a.sig.name.name == s.name.name,
        _ => false,
    }
}

/// 点号左边是 `base` 时，右边能写的名字。`from` 是写代码的模块：别的模块里没写 `pub` 的不列出。
pub fn members(p: &Program, base: &Base, from: ModId) -> Vec<(String, Sym)> {
    let w = &p.world;
    let items = |f: FileId| w.files[f].ast.as_ref().map_or(&[][..], |a| a.items.as_slice());
    let table = |m: ModId| p.tables.get(m).and_then(|t| t.as_ref());
    // 类型上的方法（`type_fn` 为假）或类型上的函数。
    let methods = |m: ModId, name: &str, type_fn: bool| -> Vec<(String, Sym)> {
        let Some(ms) = table(m).and_then(|t| t.methods.get(name)) else { return Vec::new() };
        ms.iter()
            .filter(|(_, d)| d.type_fn == type_fn && (d.public || m == from))
            .filter_map(|(n, d)| {
                let i = items(d.file).iter().position(|it| item_name(&it.kind).is_some_and(|x| x.pos == d.pos))?;
                Some((n.clone(), Sym::Item(d.file, i)))
            })
            .collect()
    };
    let def = |id: &TypeId| table(id.m).and_then(|t| t.defs.get(&id.name)).copied();
    let mut out = Vec::new();
    match base {
        Base::Module(m) => {
            if let Some(t) = table(*m) {
                // 线不写 `pub`；`std.testing` 只有测试文件能用，它的线就是给测试织入的。
                let fakes = w.std_mods.get("testing") == Some(m);
                let shown = |d: &Def| (d.public || fakes && d.kind == DefKind::Strand) && !d.test_only;
                out.extend(t.defs.iter().filter(|(_, d)| shown(d)).map(|(n, d)| (n.clone(), Sym::Item(d.file, d.item))));
            }
        }
        Base::Type(f, i) => {
            if let Some(it) = items(*f).get(*i) {
                if let ItemKind::Choice(c) = &it.kind {
                    out.extend(c.variants.iter().enumerate().map(|(k, v)| (v.name.name.clone(), Sym::Variant(*f, *i, k))));
                }
                if let Some(n) = item_name(&it.kind) {
                    out.extend(methods(w.files[*f].module, &n.name, true));
                }
            }
        }
        Base::PreludeType(n) => {
            let names: &[&str] = match n.as_str() {
                "Map" => &["new"],
                "Bytes" => &["of", "join"],
                _ => &[],
            };
            out.extend(names.iter().map(|x| ((*x).to_string(), Sym::Prelude(format!("{n}.{x}")))));
        }
        Base::Me(f, i) => {
            if let Some(ItemKind::Strand(s)) = items(*f).get(*i).map(|x| &x.kind) {
                out.extend(s.members.iter().enumerate().filter_map(|(k, mm)| Some((member_name(&mm.kind)?.name.clone(), Sym::Member(*f, *i, k)))));
            }
        }
        Base::Value(t) => match t {
            Ty::Adt(id, _) => {
                let Some(d) = def(id) else { return out };
                match &items(d.file)[d.item].kind {
                    ItemKind::Record(r) => {
                        out.extend(r.fields.iter().enumerate().filter(|(_, x)| x.visible(id.m == from)).map(|(k, x)| (x.name.name.clone(), Sym::Field(d.file, d.item, k))));
                    }
                    ItemKind::Distinct(_) => out.push(("value".into(), Sym::Prelude("distinct.value".into()))),
                    _ => {}
                }
                out.extend(methods(id.m, &id.name, false));
            }
            Ty::Iface(id) | Ty::Membrane(id) => {
                let Some(d) = def(id) else { return out };
                match &items(d.file)[d.item].kind {
                    ItemKind::Interface(x) => {
                        out.extend(x.members.iter().enumerate().map(|(k, m)| (sig_name(&m.sig).name.clone(), Sym::IfaceMember(d.file, d.item, k))));
                    }
                    ItemKind::Membrane(x) => {
                        out.extend(x.fields.iter().enumerate().map(|(k, m)| (m.name.name.clone(), Sym::MemField(d.file, d.item, k))));
                    }
                    _ => {}
                }
            }
            Ty::Handle(id) => {
                let Some(d) = def(id) else { return out };
                if let ItemKind::Strand(s) = &items(d.file)[d.item].kind {
                    out.extend(s.members.iter().enumerate().filter_map(|(k, mm)| match &mm.kind {
                        MemberKind::Tool(t) => Some((t.name.name.clone(), Sym::Member(d.file, d.item, k))),
                        MemberKind::Give(g) => Some((g.key.name.clone(), Sym::Member(d.file, d.item, k))),
                        _ => None,
                    }));
                }
            }
            Ty::Anon(fs) => out.extend(fs.iter().map(|(n, t)| (n.clone(), Sym::Part(n.clone(), t.clone())))),
            _ => {
                // 用 X 写的指向它的声明，说明和跳转都在那里；其余的没有声明。
                let in_x: Vec<(String, Sym)> = x_sema::builtin::names(t)
                    .iter()
                    .filter_map(|n| x_sema::builtin::in_x(t, n))
                    .next()
                    .and_then(|ty| Some(methods(*w.std_mods.get(x_sema::stdlib::METHODS)?, ty, false)))
                    .unwrap_or_default();
                let names = x_sema::builtin::names(t).iter().filter(|n| !in_x.iter().any(|(x, _)| x == *n));
                out.extend(names.map(|n| (n.to_string(), Sym::Builtin(t.clone(), n.to_string()))));
                out.extend(in_x);
            }
        },
    }
    out
}

impl<'a> Walk<'a, '_> {
    // ------------------------------------------------------------ 记录

    fn add(&mut self, id: &Ident, sym: Sym, decl: bool) {
        self.out.occs.push(Occ { pos: id.pos, len: id.name.chars().count() as u32, sym, decl });
    }

    fn catch(&mut self, want: Want) {
        if self.out.spot.is_some() {
            return;
        }
        self.out.spot = Some(Spot {
            want,
            locals: self.scopes.iter().flatten().cloned().collect(),
            generics: self.generics.iter().map(|g| g.name.clone()).collect(),
            strand: self.strand.map(|(i, _)| i),
            calls: self.calls.clone(),
        });
    }

    fn push(&mut self) {
        self.scopes.push(Vec::new());
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn bind(&mut self, id: &Ident, what: &'static str, ty: Ty) {
        if marked(&id.name) {
            self.catch(Want::NewName);
            return;
        }
        if self.or_again {
            if let Some(pos) = self.scopes.last().and_then(|s| s.iter().rev().find(|l| l.name == id.name)).map(|l| l.pos) {
                self.add(id, Sym::Local(self.f, pos), false);
            }
            return;
        }
        let l = Local { name: id.name.clone(), pos: id.pos, what, ty };
        self.add(id, Sym::Local(self.f, id.pos), true);
        self.out.locals.push(l.clone());
        if let Some(s) = self.scopes.last_mut() {
            s.push(l);
        }
    }

    fn gen_names(&self) -> Vec<String> {
        self.generics.iter().map(|g| g.name.clone()).collect()
    }

    fn ty_of(&self, e: &Expr) -> Ty {
        self.p.typed.ty(e)
    }

    fn bind_ty(&self, id: &Ident) -> Ty {
        self.p.typed.binds.get(&key(id)).cloned().unwrap_or(Ty::Unknown)
    }

    fn conv(&mut self, t: &Type) -> Ty {
        let gens = self.gen_names();
        self.q.conv(self.f, t, &gens)
    }

    // ------------------------------------------------------------ 查名字

    fn local(&self, n: &str) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|s| s.iter().rev().find(|l| l.name == n))
    }

    fn member(&self, n: &str) -> Option<(usize, &'a MemberKind)> {
        let (_, s) = self.strand?;
        s.members.iter().enumerate().find(|(_, m)| member_name(&m.kind).is_some_and(|x| x.name == n)).map(|(k, m)| (k, &m.kind))
    }

    fn def_in(&self, m: ModId, n: &str) -> Option<Def> {
        self.p.tables.get(m)?.as_ref()?.defs.get(n).copied()
    }

    fn lookup(&self, n: &str) -> Option<Sym> {
        if let Some(l) = self.local(n) {
            return Some(if l.what == IT { Sym::Part(n.to_string(), l.ty.clone()) } else { Sym::Local(self.f, l.pos) });
        }
        if let (Some((k, _)), Some((i, _))) = (self.member(n), self.strand) {
            return Some(Sym::Member(self.f, i, k));
        }
        if let Some(g) = self.generics.iter().rev().find(|g| g.name == n) {
            return Some(Sym::Local(self.f, g.pos));
        }
        if let Some(d) = self.def_in(self.m, n) {
            return Some(Sym::Item(d.file, d.item));
        }
        if let Some(m) = self.uses.get(n) {
            return Some(Sym::Module(*m));
        }
        prelude::contains(n).then(|| Sym::Prelude(n.to_string()))
    }

    /// 点号左边的表达式是什么。
    fn base(&mut self, e: &'a Expr) -> Base {
        let as_type = |d: Def| d.kind.is_type().then_some(Base::Type(d.file, d.item));
        match &e.kind {
            ExprKind::SelfRef => {
                if let Some((i, _)) = self.strand {
                    return Base::Me(self.f, i);
                }
            }
            ExprKind::Name(n) if self.local(n).is_none() && self.member(n).is_none() => {
                if let Some(b) = self.def_in(self.m, n).and_then(as_type) {
                    return b;
                }
                if let Some(m) = self.uses.get(n) {
                    return Base::Module(*m);
                }
                if prelude::is_type(n) {
                    return Base::PreludeType(n.clone());
                }
            }
            ExprKind::Field { base, name } => {
                if let Base::Module(m) = self.base(base) {
                    if let Some(b) = self.def_in(m, &name.name).and_then(as_type) {
                        return b;
                    }
                }
            }
            ExprKind::Index { base, .. } | ExprKind::Paren(base) => {
                if let b @ (Base::Type(..) | Base::PreludeType(_)) = self.base(base) {
                    return b;
                }
            }
            _ => {}
        }
        let mut t = self.ty_of(e);
        if t == Ty::Unknown {
            // 正写到一半的代码可能没有做类型检查：依赖、参数的类型从声明取。
            if let ExprKind::Name(n) = &e.kind {
                if let Some(l) = self.local(n) {
                    t = l.ty.clone();
                } else if let Some((_, k)) = self.member(n) {
                    t = match k {
                        MemberKind::Need(x) => self.q.iface_ref(self.f, &x.iface),
                        MemberKind::Var(x) => self.conv(&x.ty),
                        MemberKind::Keep(x) => self.conv(&x.ty),
                        _ => Ty::Unknown,
                    };
                }
            }
        }
        Base::Value(t)
    }

    fn find_member(&mut self, b: &Base, n: &str) -> Option<Sym> {
        members(self.p, b, self.m).into_iter().find(|(x, _)| x == n).map(|(_, s)| s)
    }

    // ------------------------------------------------------------ 类型

    fn ty(&mut self, t: &'a Type) {
        for term in &t.terms {
            self.path(&term.path, false);
            for a in &term.args {
                self.ty(a);
            }
        }
    }

    /// 类型、接口、线的路径：`名字` 或 `模块.名字`。返回最后一段指的声明。
    fn path(&mut self, path: &'a [Ident], iface: bool) -> Option<Sym> {
        let last = path.last()?;
        if path.len() == 1 {
            if marked(&last.name) {
                self.catch(if iface { Want::Iface } else { Want::Type });
                return None;
            }
            let s = self.lookup(&last.name)?;
            self.add(last, s.clone(), false);
            return Some(s);
        }
        let first = &path[0];
        let m = *self.uses.get(&first.name)?;
        self.add(first, Sym::Module(m), false);
        if marked(&last.name) {
            self.catch(Want::TypeIn(m, iface));
            return None;
        }
        let d = self.def_in(m, &last.name)?;
        let s = Sym::Item(d.file, d.item);
        self.add(last, s.clone(), false);
        Some(s)
    }

    fn generics(&mut self, gs: &'a [GenParam]) -> usize {
        let mark = self.generics.len();
        for g in gs {
            // `fn (s: Stack[T]) has[T: Eq](...)`：给接收者的 `T` 加上要求，不是新的参数。
            let old = self.generics.iter().find(|x| x.name == g.name.name).map(|x| x.pos);
            self.add(&g.name, Sym::Local(self.f, old.unwrap_or(g.name.pos)), old.is_none());
            for b in &g.bounds {
                if marked(&b.name) {
                    self.catch(Want::Bound);
                } else {
                    self.add(b, Sym::Bound(b.name.clone()), false);
                }
            }
            if old.is_none() {
                self.generics.push(g.name.clone());
            }
        }
        mark
    }

    fn params(&mut self, ps: &'a [Param]) {
        for p in ps {
            self.ty(&p.ty);
            let t = self.conv(&p.ty);
            self.bind(&p.name, "parameter", t);
        }
    }

    // ------------------------------------------------------------ 声明

    fn file(&mut self, ast: &'a File) {
        for u in &ast.uses {
            if u.path.iter().any(|p| marked(&p.name)) {
                let done = u.path.iter().take_while(|p| !marked(&p.name)).map(|p| p.name.clone()).collect();
                self.catch(Want::Use(done));
                continue;
            }
            let bind = u.alias.as_ref().or(u.path.last());
            let Some(bind) = bind else { continue };
            let sym = match self.uses.get(&bind.name) {
                Some(m) => Sym::Module(*m),
                None => continue,
            };
            if let Some(l) = u.path.last() {
                self.add(l, sym.clone(), false);
            }
            if let Some(a) = &u.alias {
                self.add(a, sym, false);
            }
        }
        for (i, item) in ast.items.iter().enumerate() {
            self.item(i, item);
        }
    }

    fn item(&mut self, i: usize, item: &'a Item) {
        if let Some(n) = item_name(&item.kind) {
            if marked(&n.name) {
                self.catch(Want::NewName);
            } else {
                self.add(n, Sym::Item(self.f, i), true);
            }
        }
        let gens = self.generics.len();
        self.push();
        match &item.kind {
            ItemKind::Strand(s) => {
                self.strand = Some((i, s));
                for (k, m) in s.members.iter().enumerate() {
                    self.strand_member(i, k, m);
                }
                self.strand = None;
            }
            ItemKind::Interface(x) => {
                for (k, m) in x.members.iter().enumerate() {
                    self.add(sig_name(&m.sig), Sym::IfaceMember(self.f, i, k), true);
                    let (gs, ps, ret) = match &m.sig {
                        Sig::Fn(s) => (&s.generics, &s.params, &s.ret),
                        Sig::Act(s) => (&s.generics, &s.params, &s.ret),
                    };
                    self.sig(gs, ps, ret.as_ref());
                }
            }
            ItemKind::Record(r) => {
                self.generics(&r.generics);
                for (k, x) in r.fields.iter().enumerate() {
                    self.add(&x.name, Sym::Field(self.f, i, k), true);
                    self.ty(&x.ty);
                    if let Some(e) = &x.default {
                        self.expr(e);
                    }
                }
            }
            ItemKind::Choice(c) => {
                self.generics(&c.generics);
                for (k, v) in c.variants.iter().enumerate() {
                    self.add(&v.name, Sym::Variant(self.f, i, k), true);
                    self.push();
                    self.params(v.fields.as_deref().unwrap_or(&[]));
                    self.pop();
                }
            }
            ItemKind::Distinct(d) => self.ty(&d.ty),
            ItemKind::Membrane(x) => {
                for (k, m) in x.fields.iter().enumerate() {
                    self.add(&m.name, Sym::MemField(self.f, i, k), true);
                    self.ty(&m.ty);
                }
            }
            ItemKind::Fn(d) => self.fn_decl(d),
            ItemKind::Act(a) => self.act(a),
            ItemKind::Const(c) => {
                if let Some(t) = &c.ty {
                    self.ty(t);
                }
                self.expr(&c.value);
            }
            ItemKind::Test(t) => self.block(&t.body),
        }
        self.pop();
        self.generics.truncate(gens);
    }

    fn sig(&mut self, gs: &'a [GenParam], ps: &'a [Param], ret: Option<&'a Type>) {
        let g = self.generics(gs);
        self.push();
        self.params(ps);
        if let Some(r) = ret {
            self.ty(r);
        }
        self.pop();
        self.generics.truncate(g);
    }

    fn fn_decl(&mut self, d: &'a FnDecl) {
        let g = self.generics.len();
        self.push();
        match &d.owner {
            Some(FnOwner::Receiver { name, ty, .. }) => {
                // `fn (s: Stack[T]) ...`：方括号里没有声明过的名字是泛型参数。
                for a in ty.terms.iter().flat_map(|t| &t.args).flat_map(|a| &a.terms) {
                    if let [n] = a.path.as_slice() {
                        if a.args.is_empty() && self.lookup(&n.name).is_none() {
                            self.add(n, Sym::Local(self.f, n.pos), true);
                            self.generics.push(n.clone());
                        }
                    }
                }
                self.ty(ty);
                let t = self.conv(ty);
                self.bind(name, "receiver", t);
            }
            Some(FnOwner::Type(id)) => {
                if let Some(s) = self.lookup(&id.name) {
                    self.add(id, s, false);
                }
            }
            None => {}
        }
        self.generics(&d.sig.generics);
        self.params(&d.sig.params);
        if let Some(r) = &d.sig.ret {
            self.ty(r);
        }
        self.block(&d.body);
        self.pop();
        self.generics.truncate(g);
    }

    fn act(&mut self, a: &'a ActDecl) {
        let g = self.generics(&a.sig.generics);
        self.push();
        self.params(&a.sig.params);
        let ret = match &a.sig.ret {
            Some(r) => {
                self.ty(r);
                self.conv(r)
            }
            None => Ty::Unit,
        };
        self.block(&a.forward);
        self.push();
        if let Some(b) = &a.backward_arg {
            self.bind(b, "result of forward", ret);
        }
        self.block(&a.backward);
        self.pop();
        self.pop();
        self.generics.truncate(g);
    }

    fn strand_member(&mut self, i: usize, k: usize, m: &'a Member) {
        if let Some(n) = member_name(&m.kind) {
            if marked(&n.name) {
                self.catch(Want::NewName);
            } else {
                self.add(n, Sym::Member(self.f, i, k), true);
            }
        }
        match &m.kind {
            MemberKind::Need(n) => {
                self.path(&n.iface.path, true);
            }
            MemberKind::Give(g) => {
                self.path(&g.iface.path, true);
            }
            MemberKind::Keep(x) => {
                self.ty(&x.ty);
                self.expr(&x.init);
            }
            MemberKind::Var(x) => {
                self.ty(&x.ty);
                self.expr(&x.init);
            }
            MemberKind::Const(c) => {
                if let Some(t) = &c.ty {
                    self.ty(t);
                }
                self.expr(&c.value);
            }
            MemberKind::Weave(b) => self.block(b),
            MemberKind::During(d) => self.during(d),
            MemberKind::Fn(d) => self.fn_decl(d),
            MemberKind::Act(a) => self.act(a),
            MemberKind::Tool(t) => {
                self.push();
                self.params(&t.params);
                if let Some(r) = &t.ret {
                    self.ty(r);
                }
                self.block(&t.body);
                self.pop();
            }
            MemberKind::Migrate(x) => {
                self.key(&x.keep, |k| matches!(k, MemberKind::Keep(_)));
                self.ty(&x.from);
                let t = self.conv(&x.from);
                self.push();
                self.bind(&x.binding, "value of the old version", t);
                self.block(&x.body);
                self.pop();
            }
        }
    }

    /// 线的成员的名字（`during`、`provide` 等后面的键）。
    fn key(&mut self, id: &'a Ident, ok: impl Fn(&MemberKind) -> bool) {
        if marked(&id.name) {
            let names = self.strand.map_or(Vec::new(), |(_, s)| {
                s.members.iter().filter(|m| ok(&m.kind)).filter_map(|m| member_name(&m.kind)).map(|n| n.name.clone()).collect()
            });
            self.catch(Want::Key(names));
        } else if let (Some((k, _)), Some((i, _))) = (self.member(&id.name), self.strand) {
            self.add(id, Sym::Member(self.f, i, k), false);
        }
    }

    fn during(&mut self, d: &'a During) {
        self.key(&d.dep, |k| matches!(k, MemberKind::Need(_)));
        self.block(&d.body);
    }

    // ------------------------------------------------------------ 语句

    fn block(&mut self, b: &'a Block) {
        self.push();
        for s in &b.stmts {
            self.stmt(s);
        }
        self.pop();
    }

    fn cond(&mut self, c: &'a Cond) {
        self.expr(c.value());
        if let Cond::Bind { name, .. } = c {
            self.bind(name, "const", self.bind_ty(name));
        }
    }

    fn loop_body(&mut self, label: &Option<Ident>, body: &'a Block) {
        let Some(id) = label else { return self.block(body) };
        let l = Local { name: id.name.clone(), pos: id.pos, what: "loop label", ty: Ty::Unknown };
        self.add(id, Sym::Local(self.f, id.pos), true);
        self.out.nested_labels.extend(self.labels.iter().map(|outer| (outer.pos, id.pos)));
        self.out.locals.push(l.clone());
        self.labels.push(l);
        self.block(body);
        self.labels.pop();
    }

    fn separate_labels(&mut self, f: impl FnOnce(&mut Self)) {
        let saved = std::mem::take(&mut self.labels);
        f(self);
        self.labels = saved;
    }

    fn stmt(&mut self, s: &'a Stmt) {
        match &s.kind {
            StmtKind::Unpack { pat, value } => {
                self.expr(value);
                self.pattern(pat, &self.ty_of(value));
            }
            StmtKind::Const(c) => {
                if let Some(t) = &c.ty {
                    self.ty(t);
                }
                self.expr(&c.value);
                if let Some(e) = &c.else_ {
                    self.push();
                    if let Some(b) = &e.binding {
                        let t = self.bind_ty(b);
                        let t = if t != Ty::Unknown {
                            t
                        } else if let Ty::Res(_, e) = self.ty_of(&c.value) {
                            *e
                        } else {
                            t
                        };
                        self.bind(b, "error", t);
                    }
                    self.block(&e.body);
                    self.pop();
                }
                let t = self.bind_ty(&c.name);
                self.bind(&c.name, if s.resource { "resource" } else { "const" }, t);
            }
            StmtKind::Var { name, ty, value } => {
                if let Some(t) = ty {
                    self.ty(t);
                }
                self.expr(value);
                let t = self.bind_ty(name);
                self.bind(name, "var", t);
            }
            StmtKind::Set { place, value } | StmtKind::RevAssign { place, value } => {
                self.expr(place);
                self.expr(value);
            }
            StmtKind::If { arms, else_ } => {
                for (c, b) in arms {
                    self.push();
                    self.cond(c);
                    self.block(b);
                    self.pop();
                }
                if let Some(b) = else_ {
                    self.block(b);
                }
            }
            StmtKind::For(f) => {
                self.expr(&f.iter);
                if let Some(step) = &f.step {
                    self.expr(step);
                }
                self.push();
                let (first, second) = match self.ty_of(&f.iter) {
                    Ty::Map(k, v) => (*k, *v),
                    Ty::List(t) if f.second.is_some() => (Ty::Int(x_sema::ty::IntK::I64), *t),
                    t => (for_range(&f.iter).map_or_else(|| elem(&t), |r| self.ty_of(r.lo)), Ty::Unknown),
                };
                if let Some(id) = &f.first {
                    self.bind(id, "loop variable", first);
                }
                if let Some(Some(id)) = &f.second {
                    self.bind(id, "loop variable", second);
                }
                self.loop_body(&f.label, &f.body);
                self.pop();
            }
            StmtKind::While { label, cond, body } => {
                self.push();
                self.cond(cond);
                self.loop_body(label, body);
                self.pop();
            }
            StmtKind::Trial { body, otherwise } => {
                self.block(body);
                if let Some(b) = otherwise {
                    self.block(b);
                }
            }
            StmtKind::Hold(b) => self.block(b),
            StmtKind::Draft(b) => self.separate_labels(|cx| cx.block(b)),
            StmtKind::During(d) => self.separate_labels(|cx| cx.during(d)),
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            StmtKind::Break(label) | StmtKind::Continue(label) => {
                if let Some(id) = label {
                    if marked(&id.name) {
                        self.catch(Want::Key(self.labels.iter().rev().map(|l| l.name.clone()).collect()));
                    } else if let Some(l) = self.labels.iter().rev().find(|l| l.name == id.name) {
                        self.add(id, Sym::Local(self.f, l.pos), false);
                    }
                }
            }
            StmtKind::Require(e) | StmtKind::Expect(e) | StmtKind::Wait(e) => self.expr(e),
            StmtKind::Provide { key, value } => {
                self.key(key, |k| matches!(k, MemberKind::Give(_)));
                self.expr(value);
            }
            StmtKind::Fire { action, compensate, bind, .. } => {
                self.fire(action, compensate.as_ref());
                let t = self.ty_of(action);
                if let Some(b) = bind {
                    let known = self.bind_ty(b);
                    self.bind(b, if s.resource { "resource" } else { "const" }, if known == Ty::Unknown { t } else { known });
                }
            }
            StmtKind::Apply { binding, body } => {
                self.push();
                let t = self.bind_ty(binding);
                self.bind(binding, "result of the draft", t);
                self.separate_labels(|cx| cx.block(body));
                self.pop();
            }
            StmtKind::Expr { expr, undo } => {
                self.expr(expr);
                if let Some(u) = undo {
                    self.expr(u);
                }
            }
        }
    }

    // ------------------------------------------------------------ 表达式

    fn fire(&mut self, action: &'a Expr, compensate: Option<&'a Expr>) {
        self.expr(action);
        if let Some(c) = compensate {
            let ty = self.ty_of(action);
            self.push();
            if let Some(s) = self.scopes.last_mut() {
                s.push(Local { name: "it".into(), pos: action.pos, what: IT, ty });
            }
            self.expr(c);
            self.pop();
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Qty { .. }
            | ExprKind::Char(_)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::SelfRef => {}
            ExprKind::Str(segs) => {
                for s in segs {
                    if let StrSeg::Interp(x) = s {
                        self.expr(x);
                    }
                }
            }
            ExprKind::Name(n) => {
                if marked(n) {
                    self.catch(Want::Expr);
                } else if let Some(s) = self.lookup(n) {
                    self.learn(&s, e);
                    self.add(&Ident { name: n.clone(), pos: e.pos }, s, false);
                }
            }
            ExprKind::Paren(x) | ExprKind::Do(x) | ExprKind::Reweave(x) | ExprKind::Unary { operand: x, .. } => self.expr(x),
            ExprKind::List(xs) => xs.iter().for_each(|x| self.expr(x)),
            ExprKind::Replace(deps) => {
                for (k, x) in deps {
                    self.key(k, |m| matches!(m, MemberKind::Need(n) if n.optional));
                    self.expr(x);
                }
            }
            ExprKind::Plug(ops) => ops.iter().for_each(|(_, x)| self.expr(x)),
            ExprKind::Record { ty, fields, rest } => {
                let rec = self.path(ty, false);
                if let Some(old) = rest {
                    if matches!(&old.kind, ExprKind::Name(n) if marked(n)) {
                        let t = self.ty_of(e);
                        let names = self.scopes.iter().flatten().filter(|l| l.ty == t && t != Ty::Unknown).map(|l| l.name.clone()).collect();
                        self.catch(Want::Key(names));
                    }
                    self.expr(old);
                }
                for (n, v) in fields {
                    if let Some(Sym::Item(f, i)) = rec {
                        if marked(&n.name) {
                            let given = fields.iter().map(|(x, _)| x.name.clone()).filter(|x| !marked(x)).collect();
                            self.catch(Want::RecField { file: f, item: i, given, literal: true });
                        } else if let Some(k) = self.record_field(f, i, &n.name) {
                            self.add(n, Sym::Field(f, i, k), false);
                        }
                    }
                    self.expr(v);
                }
            }
            ExprKind::Lambda { params, body } => {
                let ts = match self.ty_of(e) {
                    Ty::Func(ts, _) => ts,
                    _ => Vec::new(),
                };
                self.push();
                for (k, p) in params.iter().enumerate() {
                    self.bind(p, "lambda parameter", ts.get(k).cloned().unwrap_or(Ty::Unknown));
                }
                self.separate_labels(|cx| cx.expr(body));
                self.pop();
            }
            ExprKind::If { arms, else_ } => {
                for (c, x) in arms {
                    self.push();
                    self.cond(c);
                    self.expr(x);
                    self.pop();
                }
                self.expr(else_);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                let t = self.ty_of(scrutinee);
                for a in arms {
                    self.push();
                    self.pattern(&a.pat, &t);
                    if let Some(g) = &a.guard {
                        self.expr(g);
                    }
                    match &a.body {
                        ArmBody::Expr(x) => self.expr(x),
                        ArmBody::Block(b) => self.block(b),
                    }
                    self.pop();
                }
            }
            ExprKind::Field { base, name } => {
                self.expr(base);
                let b = self.base(base);
                if marked(&name.name) {
                    self.catch(Want::Member(b));
                } else if let Some(s) = self.find_member(&b, &name.name) {
                    self.add(name, s, false);
                }
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                self.args(callee, args);
            }
            ExprKind::Index { base, args } => {
                self.expr(base);
                args.iter().for_each(|x| self.expr(x));
            }
            ExprKind::Try { inner, context } => {
                self.expr(inner);
                if let Some(c) = context {
                    self.expr(c);
                }
            }
            ExprKind::WaitField { field, old, within } => {
                self.expr(field);
                self.expr(old);
                if let Some(x) = within {
                    self.expr(x);
                }
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Pay { call, within } => {
                self.expr(call);
                within.iter().for_each(|x| self.expr(x));
            }
            ExprKind::Fire { action, compensate } => self.fire(action, compensate.as_deref()),
            ExprKind::Together(items) => {
                for (n, x) in items {
                    self.expr(x);
                    let t = match self.ty_of(e) {
                        Ty::Anon(fs) => fs.into_iter().find(|(m, _)| *m == n.name).map(|(_, t)| t),
                        _ => None,
                    };
                    let t = t.unwrap_or_else(|| self.ty_of(x));
                    self.add(n, Sym::Part(n.name.clone(), t), true);
                }
            }
            ExprKind::TogetherFor { var, iter, limit, body } => {
                self.expr(iter);
                if let Some(l) = limit {
                    self.expr(l);
                }
                self.push();
                let t = elem(&self.ty_of(iter));
                self.bind(var, "loop variable", t);
                self.expr(body);
                self.pop();
            }
            ExprKind::Weave { strand: path, .. } => {
                self.path(path, false);
            }
        }
    }

    /// 声明的地方没有类型的局部名字，从第一次用到它的地方补上。
    fn learn(&mut self, s: &Sym, e: &Expr) {
        let Sym::Local(_, pos) = s else { return };
        let t = self.ty_of(e);
        if t == Ty::Unknown {
            return;
        }
        let all = self.out.locals.iter_mut().chain(self.scopes.iter_mut().flatten());
        for l in all.filter(|l| l.pos == *pos && l.ty == Ty::Unknown) {
            l.ty = t.clone();
        }
    }

    fn record_field(&self, f: FileId, i: usize, n: &str) -> Option<usize> {
        match &self.p.world.files[f].ast.as_ref()?.items.get(i)?.kind {
            ItemKind::Record(r) => r.fields.iter().position(|x| x.name.name == n),
            _ => None,
        }
    }

    /// 被调用的是什么。
    fn callee(&mut self, e: &'a Expr) -> Option<Sym> {
        match &e.kind {
            ExprKind::Name(n) => self.lookup(n),
            ExprKind::Field { base, name } => {
                let b = self.base(base);
                self.find_member(&b, &name.name)
            }
            ExprKind::Index { base, .. } | ExprKind::Paren(base) => self.callee(base),
            _ => None,
        }
    }

    fn args(&mut self, callee: &'a Expr, args: &'a [Arg]) {
        let sym = self.callee(callee);
        let decl = sym.as_ref().and_then(|s| params(self.p, s));
        for (k, a) in args.iter().enumerate() {
            if let Some(s) = &sym {
                let given = args.iter().filter_map(|a| a.name.as_ref()).map(|n| n.name.clone()).filter(|n| !marked(n)).collect();
                let at_name = a.name.as_ref().map(|n| n.name.clone());
                self.calls.push(Call { callee: s.clone(), given, at: k, at_name });
            }
            if let Some(n) = &a.name {
                if marked(&n.name) {
                    self.catch(Want::Expr);
                } else if let Some((f, p)) = decl.and_then(|(f, ps)| Some((f, ps.iter().find(|p| p.name.name == n.name)?))) {
                    self.add(n, Sym::Local(f, p.name.pos), false);
                } else if let Some(Sym::Builtin(t, m)) = &sym {
                    let ps = x_sema::builtin::method(t, m, None).map_or(Vec::new(), |s| s.params);
                    if let Some((_, t)) = ps.into_iter().find(|(p, _)| *p == n.name) {
                        self.add(n, Sym::Part(n.name.clone(), t), false);
                    }
                }
            }
            self.expr(&a.value);
            if sym.is_some() {
                self.calls.pop();
            }
        }
    }

    // ------------------------------------------------------------ 匹配

    fn pattern(&mut self, p: &'a Pattern, t: &Ty) {
        let (path, args) = match p {
            Pattern::Name { path, args } => (path, args),
            Pattern::Record { ty, fields, .. } => {
                let rec = self.path(ty, false);
                let types = match t {
                    Ty::Adt(id, targs) => self.q.record_fields(id, targs),
                    _ => Vec::new(),
                };
                for (n, p) in fields {
                    if let Some(Sym::Item(f, i)) = rec {
                        if marked(&n.name) {
                            let given = fields.iter().map(|(x, _)| x.name.clone()).filter(|x| !marked(x)).collect();
                            self.catch(Want::RecField { file: f, item: i, given, literal: false });
                            continue;
                        }
                        // 只写字段名的，那里是新名字。
                        if let Some(k) = self.record_field(f, i, &n.name).filter(|_| p.pos() != n.pos) {
                            self.add(n, Sym::Field(f, i, k), false);
                        }
                    }
                    let t = types.iter().find(|(m, _)| *m == n.name).map_or(Ty::Unknown, |x| x.1.clone());
                    self.pattern(p, &t);
                }
                return;
            }
            Pattern::List { items, rest, .. } => {
                let item = if let Ty::List(x) = t { (**x).clone() } else { Ty::Unknown };
                items.iter().for_each(|p| self.pattern(p, &item));
                if let Some((_, Some(id))) = rest {
                    self.bind(id, "match binding", t.clone());
                }
                return;
            }
            Pattern::Or(ps) => {
                // 第一个里的是新名字，后面的说的是同一个。
                self.pattern(&ps[0], t);
                let was = std::mem::replace(&mut self.or_again, true);
                ps[1..].iter().for_each(|p| self.pattern(p, t));
                self.or_again = was;
                return;
            }
            Pattern::Wild(_) | Pattern::Lit(_) | Pattern::Range { .. } => {
                p.lits().into_iter().for_each(|e| self.expr(e));
                return;
            }
        };
        let Some(last) = path.last() else { return };
        if marked(&last.name) && path.len() == 1 {
            self.catch(Want::Pattern(t.clone()));
            return;
        }
        // 几个错误类型并列（`A | B`）：分支在其中一个里。
        let said = |t: &Ty| path.len() < 2 || matches!(t, Ty::Adt(id, _) if id.name == path[path.len() - 2].name);
        let t = match t {
            Ty::Union(ts) => ts.iter().find(|t| said(t) && (marked(&last.name) || has_variant(self.p, t, &last.name))).unwrap_or(t),
            t => t,
        };
        let mut choice = match t {
            Ty::Adt(id, _) => self.def_in(id.m, &id.name).filter(|d| d.kind == DefKind::Choice).map(|d| (d.file, d.item)),
            _ => None,
        };
        // 写出了类型：`Shape.circle(r)`。
        if path.len() > 1 {
            if let Some(Sym::Item(f, i)) = self.path(&path[..path.len() - 1], false) {
                choice = Some((f, i));
            }
            if marked(&last.name) {
                self.catch(Want::Pattern(t.clone()));
                return;
            }
        }
        let inner: Vec<Ty> = match (t, last.name.as_str()) {
            (Ty::Opt(x), "some") => vec![(**x).clone()],
            (Ty::Res(x, _), "ok") => vec![(**x).clone()],
            (Ty::Res(_, x), "err") => vec![(**x).clone()],
            (Ty::Adt(id, targs), _) => self
                .q
                .variants(id, targs)
                .into_iter()
                .find(|(n, _)| *n == last.name)
                .and_then(|(_, fs)| fs)
                .map_or(Vec::new(), |fs| fs.into_iter().map(|(_, t)| t).collect()),
            _ => Vec::new(),
        };
        let variant = choice.and_then(|(f, i)| match &self.p.world.files[f].ast.as_ref()?.items.get(i)?.kind {
            ItemKind::Choice(c) => Some(Sym::Variant(f, i, c.variants.iter().position(|v| v.name.name == last.name)?)),
            _ => None,
        });
        if let Some(v) = variant {
            self.add(last, v, false);
        } else if (prelude::VARIANTS.contains(&last.name.as_str()) || is_prelude_err(&last.name)) && !matches!(self.p.typed.pats.get(&key(p)), Some(PatRef::Bind)) {
            self.add(last, Sym::Prelude(last.name.clone()), false);
        } else if path.len() == 1 && args.is_none() {
            self.bind(last, "match binding", t.clone());
        }
        for (k, a) in args.iter().flatten().enumerate() {
            self.pattern(a, inner.get(k).unwrap_or(&Ty::Unknown));
        }
    }
}

/// `t` 是有分支 `n` 的选择类型。
fn has_variant(p: &Program, t: &Ty, n: &str) -> bool {
    let Ty::Adt(id, _) = t else { return false };
    let d = p.tables.get(id.m).and_then(|t| t.as_ref()).and_then(|t| t.defs.get(&id.name));
    let item = d.and_then(|d| p.world.files[d.file].ast.as_ref()?.items.get(d.item));
    matches!(item.map(|i| &i.kind), Some(ItemKind::Choice(c)) if c.variants.iter().any(|v| v.name.name == n))
}

/// `for` 每次取到的类型。
fn elem(t: &Ty) -> Ty {
    match t {
        Ty::List(x) | Ty::Range(x) => (**x).clone(),
        // `many` 的依赖：一次一根线（types.md 9.6）。
        Ty::Iface(_) => t.clone(),
        _ => Ty::Unknown,
    }
}
