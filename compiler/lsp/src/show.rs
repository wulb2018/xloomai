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
        format!("模块 `{}`", self.p.world.modules[self.p.world.files[f].module].name)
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
                shown(cap(self.src(*f).decl(m.pos, stop)), format!("线 `{}`", x.name.name), doc(&m.doc), kind)
            }
            Sym::IfaceMember(f, i, k) => {
                let ItemKind::Interface(x) = &self.item(*f, *i)?.kind else { return None };
                let m = x.members.get(*k)?;
                shown(self.src(*f).decl(m.pos, Stop::Whole), format!("接口 `{}`", x.name.name), doc(&m.doc), Kind::Method)
            }
            Sym::Field(f, i, k) => {
                let ItemKind::Record(x) = &self.item(*f, *i)?.kind else { return None };
                let m = x.fields.get(*k)?;
                shown(self.src(*f).decl(m.name.pos, Stop::Part), format!("记录 `{}`", x.name.name), doc(&m.doc), Kind::Field)
            }
            Sym::Variant(f, i, k) => {
                let ItemKind::Choice(x) = &self.item(*f, *i)?.kind else { return None };
                let m = x.variants.get(*k)?;
                let code = format!("{}.{}", x.name.name, self.src(*f).decl(m.name.pos, Stop::Part));
                shown(code, format!("选择 `{}`", x.name.name), doc(&m.doc), Kind::EnumMember)
            }
            Sym::MemField(f, i, k) => {
                let ItemKind::Membrane(x) = &self.item(*f, *i)?.kind else { return None };
                let m = x.fields.get(*k)?;
                shown(format!("field {}", self.src(*f).decl(m.name.pos, Stop::Part)), format!("膜 `{}`", x.name.name), doc(&m.doc), Kind::Field)
            }
            Sym::Local(f, pos) => {
                let (code, kind) = match local {
                    Some(l) if matches!(l.what, "const" | "var") => (typed(&format!("{} {}", l.what, l.name), &l.ty), Kind::Variable),
                    Some(l) if l.what != "参数" => (typed(&l.name, &l.ty), Kind::Variable),
                    // 参数、泛型参数、分支带的数据：照声明的原文，范围限制也看得见。
                    _ => (self.src(*f).decl(*pos, Stop::Part), Kind::Variable),
                };
                let place = local.map_or(String::new(), |l| if matches!(l.what, "const" | "var") { String::new() } else { l.what.to_string() });
                shown(code, place, self.param_doc(*f, *pos), kind)
            }
            Sym::Part(n, t) => shown(typed(n, t), String::new(), Vec::new(), Kind::Field),
            Sym::Bound(n) => {
                let d = BOUNDS.iter().find(|(b, _)| b == n)?.1;
                shown(n.clone(), "泛型参数的要求".into(), vec![d.into()], Kind::Interface)
            }
            Sym::Builtin(t, n) => {
                let sig = builtin::method(t, n, self.p.world.std_mods.get("collections").copied())?;
                let ps: Vec<String> = sig.params.iter().map(|(n, t)| format!("{n}: {}", plain(t))).collect();
                let var = if sig.recv_mut { "var " } else { "" };
                let code = format!("fn ({var}self: {}) {n}({}) -> {}", plain(t), ps.join(", "), plain(&sig.ret));
                Some(Shown { code, place: "内置方法".into(), doc: Vec::new(), kind: Kind::Method, params: Some(ps) })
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
    ("Eq", "能用 `==`、`!=` 比较是否相等。"),
    ("Order", "能比较大小，也能比较是否相等。"),
    ("Hash", "能作 `Map` 的键。"),
    ("Json", "能编码成 JSON、从 JSON 解码。"),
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
        "Bool" => ("Bool", "`true` 或 `false`。"),
        "I8" => ("I8", "8 位有符号整数。"),
        "I16" => ("I16", "16 位有符号整数。"),
        "I32" => ("I32", "32 位有符号整数。"),
        "I64" => ("I64", "64 位有符号整数。没有写明类型的整数就是它。"),
        "U8" => ("U8", "8 位无符号整数。"),
        "U16" => ("U16", "16 位无符号整数。"),
        "U32" => ("U32", "32 位无符号整数。"),
        "U64" => ("U64", "64 位无符号整数。"),
        "F32" => ("F32", "32 位浮点数。"),
        "F64" => ("F64", "64 位浮点数。没有写明类型的小数就是它。"),
        "Char" => ("Char", "一个 Unicode 字符。"),
        "String" => ("String", "UTF-8 文本。插值写 `\"\\{值}\"`。"),
        "Bytes" => ("Bytes", "一串字节。用 `Bytes.of(列表)`、`Bytes.join(几段)` 或者 `文字.bytes()` 得到。"),
        "Unit" => ("Unit", "没有内容的值，写作 `()`。"),
        "Duration" => ("Duration", "一段时间，例如 `100ms`、`8s`。"),
        "Tokens" => ("Tokens", "token 数，例如 `2000tok`。"),
        "List" => ("List[T]", "列表。`xs[i]` 越界时断线，不确定时用 `get`。"),
        "Map" => ("Map[K, V]", "映射，各项按插入的顺序排列。用 `Map.new()` 建一个空的。"),
        "Option" => ("Option[T]", "`some(值)` 或 `none`。"),
        "Result" => ("Result[T, E]", "`ok(值)` 或 `err(错误)`。"),
        "RangeErr" => ("RangeErr", "`narrow` 和取整函数装不下时的错误。"),
        "OverBudget" => ("OverBudget", "超出 `within` 预算时的错误。"),
        "Preview" => ("Preview[T]", "工具的 `draft` 返回给模型看的预览。"),
        "some" => ("some(value: T) -> Option[T]", "有值。"),
        "none" => ("none", "没有值。"),
        "ok" => ("ok(value: T) -> Result[T, E]", "成功。"),
        "err" => ("err(error: E) -> Result[T, E]", "失败。"),
        "log" => ("log(text: String)", "写一条日志。"),
        "fail" => ("fail(reason: String)", "程序出现 bug：这根线断线。能预料的失败用 `Result`。"),
        "copy" => ("copy(value: T) -> T", "把值复制进线的内存区，才能存进线的字段。"),
        "widen" => ("widen(x: N) -> M", "换成范围更大的数字类型，不丢信息。目标类型由期望的类型决定。"),
        "narrow" => ("narrow[M](x: N) -> Result[M, RangeErr]", "换成任意数字类型，装不下时返回错误。"),
        "wrap" => ("wrap[M](x: N) -> M", "换成另一种整数类型，装不下的高位直接去掉。"),
        "round" => ("round(x: F) -> Result[N, RangeErr]", "四舍五入，正好一半时远离 0；超出范围时返回错误。"),
        "floor" => ("floor(x: F) -> Result[N, RangeErr]", "向下取整，超出范围时返回错误。"),
        "ceil" => ("ceil(x: F) -> Result[N, RangeErr]", "向上取整，超出范围时返回错误。"),
        "trunc" => ("trunc(x: F) -> Result[N, RangeErr]", "去掉小数部分，超出范围时返回错误。"),
        "Map.new" => ("Map.new() -> Map[K, V]", "建一个空的映射，类型由期望的类型决定。"),
        "Bytes.of" => ("Bytes.of(items: List[U8]) -> Bytes", "由一个个字节组成。"),
        "Bytes.join" => ("Bytes.join(parts: List[Bytes]) -> Bytes", "把几段接成一段。"),
        "distinct.value" => ("value", "取出区分类型里面的值。"),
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
