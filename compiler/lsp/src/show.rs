//! 一个名字的说明：声明的原文、所在的地方、文档注释。悬停、补全、参数提示共用。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use x_sema::load::FileId;
use x_sema::resolve::DefKind;
use x_sema::ty::Ty;
use x_sema::{builtin, prelude, Program};
use x_syntax::ast::*;

use crate::index::{params, Local, Sym};
use crate::text::{Src, Stop};

/// LSP 的补全项种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Method = 2,
    Function = 3,
    Field = 5,
    Variable = 6,
    Class = 7,
    Interface = 8,
    Module = 9,
    Enum = 13,
    Keyword = 14,
    EnumMember = 20,
    Constant = 21,
    Struct = 22,
    TypeParameter = 25,
}

pub struct Shown {
    /// X 代码。
    pub code: String,
    /// 在哪里，例如 "模块 `geometry`"。
    pub place: String,
    pub doc: Vec<String>,
    pub kind: Kind,
    /// 各个参数的写法（`名字: 类型`）；不能调用时为 `None`。
    pub params: Option<Vec<String>>,
}

/// 一次分析的结果，加上各个文件的源码。
pub struct View {
    pub p: Program,
    srcs: RefCell<HashMap<FileId, Rc<Src>>>,
}

impl View {
    pub fn new(p: Program) -> View {
        View { p, srcs: RefCell::new(HashMap::new()) }
    }

    pub fn src(&self, f: FileId) -> Rc<Src> {
        self.srcs.borrow_mut().entry(f).or_insert_with(|| Rc::new(Src::new(&self.p.world.files[f].src))).clone()
    }

    pub fn item(&self, f: FileId, i: usize) -> Option<&Item> {
        self.p.world.files.get(f)?.ast.as_ref()?.items.get(i)
    }

    fn module(&self, f: FileId) -> String {
        format!("module `{}`", self.p.world.modules[self.p.world.files[f].module].name)
    }

    /// 声明的名字在哪里。内置和预置的名字没有声明。
    pub fn place(&self, s: &Sym) -> Option<(FileId, Pos, u32)> {
        let id = |f: FileId, n: &Ident| Some((f, n.pos, n.name.chars().count() as u32));
        match *s {
            Sym::Module(m) => {
                let f = *self.p.world.modules.get(m)?.files.first()?;
                Some((f, Pos { line: 1, col: 1 }, 0))
            }
            Sym::Item(f, i) => id(f, crate::index::item_name(&self.item(f, i)?.kind)?),
            Sym::Member(f, i, k) => match &self.item(f, i)?.kind {
                ItemKind::Strand(x) => id(f, crate::index::member_name(&x.members.get(k)?.kind)?),
                _ => None,
            },
            Sym::IfaceMember(f, i, k) => match &self.item(f, i)?.kind {
                ItemKind::Interface(x) => id(f, crate::index::sig_name(&x.members.get(k)?.sig)),
                _ => None,
            },
            Sym::Field(f, i, k) => match &self.item(f, i)?.kind {
                ItemKind::Record(x) => id(f, &x.fields.get(k)?.name),
                _ => None,
            },
            Sym::Variant(f, i, k) => match &self.item(f, i)?.kind {
                ItemKind::Choice(x) => id(f, &x.variants.get(k)?.name),
                _ => None,
            },
            Sym::MemField(f, i, k) => match &self.item(f, i)?.kind {
                ItemKind::Membrane(x) => id(f, &x.fields.get(k)?.name),
                _ => None,
            },
            Sym::Local(f, pos) => Some((f, pos, self.src(f).end_col(pos) - pos.col)),
            Sym::Builtin(..) | Sym::Prelude(_) | Sym::Part(..) | Sym::Bound(_) => None,
        }
    }

    /// `local`：局部名字在本文件索引里的那一条。
    pub fn describe(&self, s: &Sym, local: Option<&Local>) -> Option<Shown> {
        let doc = |d: &Option<Doc>| d.as_ref().map_or(Vec::new(), |d| d.lines.clone());
        let ps = params(&self.p, s).map(|(f, ps)| ps.iter().map(|p| self.src(f).decl(p.name.pos, Stop::Part)).collect());
        let shown = |code: String, place: String, doc: Vec<String>, kind: Kind| Some(Shown { code, place, doc, kind, params: ps.clone() });
        match s {
            Sym::Module(m) => {
                let m = self.p.world.modules.get(*m)?;
                shown(format!("use {}", m.name), String::new(), Vec::new(), Kind::Module)
            }
            Sym::Item(f, i) => {
                let it = self.item(*f, *i)?;
                let src = self.src(*f);
                let (code, kind) = match &it.kind {
                    ItemKind::Strand(x) => (self.strand(*f, it, x), Kind::Class),
                    ItemKind::Interface(_) => (src.decl(it.pos, Stop::Whole), Kind::Interface),
                    ItemKind::Record(_) | ItemKind::Membrane(_) => (src.decl(it.pos, Stop::Whole), Kind::Struct),
                    ItemKind::Choice(_) => (src.decl(it.pos, Stop::Whole), Kind::Enum),
                    ItemKind::Distinct(_) => (src.decl(it.pos, Stop::Whole), Kind::Struct),
                    ItemKind::Fn(d) if d.owner.is_some() => (src.decl(it.pos, Stop::Head), Kind::Method),
                    ItemKind::Fn(_) | ItemKind::Act(_) => (src.decl(it.pos, Stop::Head), Kind::Function),
                    ItemKind::Const(_) => (src.decl(it.pos, Stop::Whole), Kind::Constant),
                    ItemKind::Test(_) => return None,
                };
                shown(cap(code), self.module(*f), doc(&it.doc), kind)
            }
            Sym::Member(f, i, k) => {
                let it = self.item(*f, *i)?;
                let ItemKind::Strand(x) = &it.kind else { return None };
                let m = x.members.get(*k)?;
                let (stop, kind) = match &m.kind {
                    MemberKind::Fn(_) | MemberKind::Act(_) | MemberKind::Tool(_) => (Stop::Head, Kind::Method),
                    MemberKind::Const(_) => (Stop::Whole, Kind::Constant),
                    MemberKind::Need(_) | MemberKind::Give(_) => (Stop::Whole, Kind::Interface),
                    _ => (Stop::Whole, Kind::Variable),
                };
                shown(cap(self.src(*f).decl(m.pos, stop)), format!("strand `{}`", x.name.name), doc(&m.doc), kind)
            }
            Sym::IfaceMember(f, i, k) => {
                let ItemKind::Interface(x) = &self.item(*f, *i)?.kind else { return None };
                let m = x.members.get(*k)?;
                shown(self.src(*f).decl(m.pos, Stop::Whole), format!("interface `{}`", x.name.name), doc(&m.doc), Kind::Method)
            }
            Sym::Field(f, i, k) => {
                let ItemKind::Record(x) = &self.item(*f, *i)?.kind else { return None };
                let m = x.fields.get(*k)?;
                shown(self.src(*f).decl(m.private.unwrap_or(m.name.pos), Stop::Part), format!("record `{}`", x.name.name), doc(&m.doc), Kind::Field)
            }
            Sym::Variant(f, i, k) => {
                let ItemKind::Choice(x) = &self.item(*f, *i)?.kind else { return None };
                let m = x.variants.get(*k)?;
                let code = format!("{}.{}", x.name.name, self.src(*f).decl(m.name.pos, Stop::Part));
                shown(code, format!("choice `{}`", x.name.name), doc(&m.doc), Kind::EnumMember)
            }
            Sym::MemField(f, i, k) => {
                let ItemKind::Membrane(x) = &self.item(*f, *i)?.kind else { return None };
                let m = x.fields.get(*k)?;
                shown(format!("field {}", self.src(*f).decl(m.name.pos, Stop::Part)), format!("membrane `{}`", x.name.name), doc(&m.doc), Kind::Field)
            }
            Sym::Local(f, pos) => {
                let (code, kind) = match local {
                    Some(l) if matches!(l.what, "const" | "var") => (typed(&format!("{} {}", l.what, l.name), &l.ty), Kind::Variable),
                    Some(l) if l.what != "parameter" => (typed(&l.name, &l.ty), Kind::Variable),
                    // 参数、泛型参数、分支带的数据：照声明的原文，范围限制也看得见。
                    _ => (self.src(*f).decl(*pos, Stop::Part), Kind::Variable),
                };
                let place = local.map_or(String::new(), |l| if matches!(l.what, "const" | "var") { String::new() } else { l.what.to_string() });
                shown(code, place, self.param_doc(*f, *pos), kind)
            }
            Sym::Part(n, t) => shown(typed(n, t), String::new(), Vec::new(), Kind::Field),
            Sym::Bound(n) => {
                let d = BOUNDS.iter().find(|(b, _)| b == n)?.1;
                shown(n.clone(), "constraint on a type parameter".into(), vec![d.into()], Kind::Interface)
            }
            Sym::Builtin(t, n) => {
                let sig = builtin::method(t, n, self.p.world.std_mods.get("collections").copied())?;
                let ps: Vec<String> = sig.params.iter().map(|(n, t)| format!("{n}: {}", plain(t))).collect();
                let var = if sig.recv_mut { "var " } else { "" };
                let code = format!("fn ({var}self: {}) {n}({}) -> {}", plain(t), ps.join(", "), plain(&sig.ret));
                Some(Shown { code, place: "built-in method".into(), doc: Vec::new(), kind: Kind::Method, params: Some(ps) })
            }
            Sym::Prelude(n) => {
                let (code, d) = prelude_doc(n)?;
                let kind = if prelude::is_type(n) {
                    Kind::Struct
                } else if prelude::VARIANTS.contains(&n.as_str()) {
                    Kind::EnumMember
                } else if n == "distinct.value" {
                    Kind::Field
                } else {
                    Kind::Function
                };
                let params = code.split_once('(').and_then(|(_, r)| r.split_once(')')).map(|(p, _)| if p.is_empty() { Vec::new() } else { vec![p.to_string()] });
                Some(Shown { code: code.into(), place: String::new(), doc: vec![d.into()], kind, params })
            }
        }
    }

    /// 线的样子：第一行，加上它需要、提供的东西和工具。
    fn strand(&self, f: FileId, it: &Item, x: &Strand) -> String {
        let src = self.src(f);
        let mut out = src.decl(it.pos, Stop::Head) + " {";
        for m in &x.members {
            let stop = match &m.kind {
                MemberKind::Need(_) | MemberKind::Give(_) => Stop::Whole,
                MemberKind::Tool(_) => Stop::Head,
                _ => continue,
            };
            for l in src.decl(m.pos, stop).lines() {
                out.push_str("\n    ");
                out.push_str(l);
            }
        }
        out + "\n}"
    }

    /// 参数的说明：所在声明的文档注释里 `名字: ...` 那一行（spec/agent.md 第 1 节）。
    fn param_doc(&self, f: FileId, pos: Pos) -> Vec<String> {
        let Some(ast) = self.p.world.files.get(f).and_then(|x| x.ast.as_ref()) else { return Vec::new() };
        let mut found = Vec::new();
        let mut look = |ps: &[Param], d: &Option<Doc>| {
            if let (Some(p), Some(d)) = (ps.iter().find(|p| p.name.pos == pos), d) {
                let head = format!("{}:", p.name.name);
                found.extend(d.lines.iter().filter_map(|l| l.trim().strip_prefix(&head)).map(|l| l.trim().to_string()));
            }
        };
        for it in &ast.items {
            match &it.kind {
                ItemKind::Fn(d) => look(&d.sig.params, &it.doc),
                ItemKind::Act(a) => look(&a.sig.params, &it.doc),
                ItemKind::Interface(x) => {
                    for m in &x.members {
                        match &m.sig {
                            Sig::Fn(s) => look(&s.params, &m.doc),
                            Sig::Act(s) => look(&s.params, &m.doc),
                        }
                    }
                }
                ItemKind::Choice(c) => {
                    for v in &c.variants {
                        look(v.fields.as_deref().unwrap_or(&[]), &v.doc);
                    }
                }
                ItemKind::Strand(s) => {
                    for m in &s.members {
                        match &m.kind {
                            MemberKind::Fn(d) => look(&d.sig.params, &m.doc),
                            MemberKind::Act(a) => look(&a.sig.params, &m.doc),
                            MemberKind::Tool(t) => look(&t.params, &m.doc),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        found
    }

    /// 选择类型的定义。
    pub fn choice(&self, t: &Ty) -> Option<(FileId, usize, &Choice)> {
        let Ty::Adt(id, _) = t else { return None };
        let d = *self.p.tables.get(id.m)?.as_ref()?.defs.get(&id.name)?;
        match (&d.kind, &self.item(d.file, d.item)?.kind) {
            (DefKind::Choice, ItemKind::Choice(c)) => Some((d.file, d.item, c)),
            _ => None,
        }
    }
}

/// 泛型参数能写的要求（spec/types.md）。
pub const BOUNDS: &[(&str, &str)] = &[
    ("Eq", "Can be compared with `==` and `!=`."),
    ("Order", "Can be ordered, and compared for equality."),
    ("Hash", "Can be a key of a `Map`."),
    ("Json", "Can be encoded as JSON and decoded from JSON."),
];

fn plain(t: &Ty) -> String {
    t.to_string().replace("#U", "U")
}

fn typed(head: &str, t: &Ty) -> String {
    match t {
        Ty::Unknown => head.to_string(),
        t => format!("{head}: {}", plain(t)),
    }
}

/// 很长的声明只留开头。
fn cap(s: String) -> String {
    const MAX: usize = 30;
    if s.lines().count() <= MAX {
        return s;
    }
    s.lines().take(MAX).collect::<Vec<_>>().join("\n") + "\n// ……"
}

/// 预置名字的写法和说明（spec/modules.md 第 5 节，types.md 第 4、11 节）。
fn prelude_doc(n: &str) -> Option<(&'static str, &'static str)> {
    Some(match n {
        "Bool" => ("Bool", "`true` or `false`."),
        "I8" => ("I8", "A signed 8-bit integer."),
        "I16" => ("I16", "A signed 16-bit integer."),
        "I32" => ("I32", "A signed 32-bit integer."),
        "I64" => ("I64", "A signed 64-bit integer, the type of a whole number when no type is given."),
        "U8" => ("U8", "An unsigned 8-bit integer."),
        "U16" => ("U16", "An unsigned 16-bit integer."),
        "U32" => ("U32", "An unsigned 32-bit integer."),
        "U64" => ("U64", "An unsigned 64-bit integer."),
        "F32" => ("F32", "A 32-bit float."),
        "F64" => ("F64", "A 64-bit float, the type of a fraction when no type is given."),
        "Char" => ("Char", "A Unicode character."),
        "String" => ("String", "UTF-8 text. Insert a value with `\"\\{value}\"`."),
        "Bytes" => ("Bytes", "A sequence of bytes. Get one with `Bytes.of(list)`, `Bytes.join(parts)` or `text.bytes()`."),
        "Unit" => ("Unit", "A value with no content, written `()`."),
        "Duration" => ("Duration", "A length of time, such as `100ms` or `8s`."),
        "Tokens" => ("Tokens", "A number of tokens, such as `2000tok`."),
        "List" => ("List[T]", "A list. `xs[i]` breaks the strand when i is out of range; use `get` when you are not sure."),
        "Map" => ("Map[K, V]", "A map, in the order the items were inserted. Make an empty one with `Map.new()`."),
        "Option" => ("Option[T]", "`some(value)` or `none`."),
        "Result" => ("Result[T, E]", "`ok(value)` or `err(error)`."),
        "RangeErr" => ("RangeErr", "The error of `narrow` and the rounding functions when the value does not fit."),
        "OverBudget" => ("OverBudget", "The error when the `within` budget is exceeded."),
        "Preview" => ("Preview[T]", "The preview that the `draft` of a tool shows to the model."),
        "some" => ("some(value: T) -> Option[T]", "There is a value."),
        "none" => ("none", "There is no value."),
        "ok" => ("ok(value: T) -> Result[T, E]", "Success."),
        "err" => ("err(error: E) -> Result[T, E]", "Failure."),
        "log" => ("log(text: String)", "Writes a line to the log."),
        "fail" => ("fail(reason: String)", "For a bug in the program: this strand breaks. For failures you can expect use `Result`."),
        "copy" => ("copy(value: T) -> T", "Copies a value into the memory of the strand, so that it can be stored in a field of the strand."),
        "widen" => ("widen(x: N) -> M", "Converts to a number type with a larger range, without losing anything. The expected type decides the target."),
        "narrow" => ("narrow[M](x: N) -> Result[M, RangeErr]", "Converts to any number type, and returns an error if the value does not fit."),
        "wrap_to" => ("wrap_to[M](x: N) -> M", "Converts to another integer type and drops the high bits that do not fit."),
        "round" => ("round(x: F) -> Result[N, RangeErr]", "Rounds to the nearest whole number, and halves away from 0; returns an error if the result is out of range."),
        "floor" => ("floor(x: F) -> Result[N, RangeErr]", "Rounds down; returns an error if the result is out of range."),
        "ceil" => ("ceil(x: F) -> Result[N, RangeErr]", "Rounds up; returns an error if the result is out of range."),
        "trunc" => ("trunc(x: F) -> Result[N, RangeErr]", "Drops the fraction; returns an error if the result is out of range."),
        "Map.new" => ("Map.new() -> Map[K, V]", "Makes an empty map. The expected type decides its type."),
        "Bytes.of" => ("Bytes.of(items: List[U8]) -> Bytes", "Made of the given bytes."),
        "Bytes.join" => ("Bytes.join(parts: List[Bytes]) -> Bytes", "Joins several pieces into one."),
        "distinct.value" => ("value", "Takes the value out of a distinct type."),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    /// 每个预置名字都有说明。
    #[test]
    fn every_prelude_name_is_documented() {
        for n in x_sema::prelude::TYPES.iter().chain(x_sema::prelude::VALUES) {
            assert!(super::prelude_doc(n).is_some(), "{n}");
        }
    }
}
