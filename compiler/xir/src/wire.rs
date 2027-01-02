//! 跨机器的接口（spec/remote.md）：接口描述，以及新旧版本能不能连接。
//!
//! 值的编码由宿主按类型表进行（remote.md 第 4 节），不在这里。这里只有双方都要用、必须一致的部分。

use std::collections::{HashMap, HashSet};

use crate::ir::{FieldLayout, Iface, IfaceMember, MemberKind, Pos, TypeDecl, TypeKind, Unit, Version};
use crate::xtype::{self, XType};

/// 接口描述的文本最多多少字节。
pub const MAX_TEXT: usize = 64 * 1024;
/// 一个接口最多用到多少个自己定义的类型。
pub const MAX_TYPES: usize = 256;
/// 一次调用的参数、一个结果编码以后最多多少字节。
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// 解码出的值最多占多少内存（remote.md 第 6 节的算法）。
pub const MAX_MEMORY: usize = 64 * 1024 * 1024;
/// 值最多嵌套多少层。
pub const MAX_DEPTH: usize = 100;

/// 接口描述：一个 `remote` 接口和它直接、间接用到的全部类型。
#[derive(Debug, Clone, PartialEq)]
pub struct Decl {
    pub iface: Iface,
    pub types: Vec<TypeDecl>,
}

impl Decl {
    /// 从单元里取出一个接口的描述。
    pub fn of(unit: &Unit, name: &str) -> Result<Decl, String> {
        let iface = unit.ifaces.iter().find(|i| i.name == name).ok_or_else(|| format!("the unit has no interface `{name}`"))?;
        if !iface.remote {
            return Err(format!("interface `{name}` is not remote, so it cannot be used from another machine"));
        }
        let used = check(iface, &unit.types).map_err(|(_, m)| m)?;
        let types = unit.types.iter().filter(|t| used.contains(t.name.as_str())).cloned().collect();
        Ok(Decl { iface: iface.clone(), types })
    }

    /// 握手时发给对方的文本：一个只有类型表和这个接口的库单元。
    pub fn text(&self) -> String {
        crate::print(&Unit {
            version: Version::V0_2,
            name: self.iface.name.clone(),
            library: true,
            types: self.types.clone(),
            ifaces: vec![self.iface.clone()],
            ..Unit::default()
        })
    }

    /// 读对方发来的描述。文本不可信：先检查上限，再校验。
    pub fn parse(text: &str) -> Result<Decl, String> {
        if text.len() > MAX_TEXT {
            return Err(format!("the interface description has {} bytes, and at most {MAX_TEXT} are allowed", text.len()));
        }
        let first = |ds: Vec<crate::Diag>| match ds.into_iter().next() {
            Some(d) => {
                // 诊断会引用原文，截短以后再给出。
                let msg: String = d.message.chars().take(200).collect();
                Err(format!("line {} of the interface description is wrong ({}): {msg}", d.line, d.code))
            }
            None => Ok(()),
        };
        let (unit, diags) = crate::parse(text);
        first(diags)?;
        // 校验按类型的引用递归，先限制个数，免得很长的引用链用光栈。
        if unit.types.len() > MAX_TYPES {
            return Err(format!("the interface description has {} types, and at most {MAX_TYPES} are allowed", unit.types.len()));
        }
        let only = Unit {
            version: unit.version,
            name: unit.name.clone(),
            library: true,
            types: unit.types.clone(),
            ifaces: unit.ifaces.clone(),
            ..Unit::default()
        };
        if unit.version != Version::V0_2 || unit != only || unit.ifaces.len() != 1 {
            return Err("an interface description must be a library unit of xir 0.2 with only a type table and one interface".into());
        }
        first(crate::verify(&unit))?;
        Decl::of(&unit, &unit.ifaces[0].name)
    }
}

/// 检查 `remote` 接口的成员和类型（X1015），返回直接、间接用到的类型。
/// 类型表里缺少的类型不在这里报（X1010）。
pub(crate) fn check<'a>(i: &'a Iface, types: &'a [TypeDecl]) -> Result<HashSet<&'a str>, (Pos, String)> {
    let table: HashMap<&str, &TypeDecl> = types.iter().map(|t| (t.name.as_str(), t)).collect();
    let mut used = HashSet::new();
    for m in &i.members {
        if m.kind == MemberKind::Act {
            return Err((m.pos, format!("member `{1}` of remote interface `{0}` is an act, so it cannot be used from another machine", i.name, m.name)));
        }
        if m.pay {
            return Err((m.pos, format!("member `{1}` of remote interface `{0}` has uses pay, so it cannot be used from another machine", i.name, m.name)));
        }
        let mut todo: Vec<&str> = m.params.iter().map(|(_, t)| t.as_str()).chain([m.ret.as_str()]).collect();
        while let Some(text) = todo.pop() {
            let Ok(t) = xtype::parse(text) else { continue };
            if has_preview(&t) {
                return Err((m.pos, format!("member `{1}` of remote interface `{0}` uses Preview, so it cannot be used from another machine", i.name, m.name)));
            }
            let mut names = Vec::new();
            xtype::user_types(&t, &mut names);
            for n in names {
                let Some(d) = table.get(n.as_str()) else { continue };
                if used.insert(d.name.as_str()) {
                    todo.extend(texts(d));
                }
            }
        }
    }
    if used.len() > MAX_TYPES {
        return Err((i.pos, format!("remote interface `{}` uses {} types of your own, and at most {MAX_TYPES} are allowed", i.name, used.len())));
    }
    Ok(used)
}

fn has_preview(t: &XType) -> bool {
    match t {
        XType::Union(ms) => ms.iter().any(has_preview),
        XType::Named { name, args } => name == "Preview" || args.iter().any(has_preview),
    }
}

/// 一个类型声明里写到的类型文本。
fn texts(d: &TypeDecl) -> Vec<&str> {
    match &d.kind {
        TypeKind::Distinct { base } => vec![base.as_str()],
        TypeKind::Record { fields, .. } => fields.iter().map(|f| f.ty.as_str()).collect(),
        TypeKind::Choice { variants, .. } => variants.iter().flat_map(|v| &v.fields).map(|f| f.ty.as_str()).collect(),
    }
}

/// 调用方能不能连到提供方（remote.md 第 5 节）。不能时返回原因。
pub fn compatible(consumer: &Decl, provider: &Decl) -> Result<(), String> {
    let (c, p) = (&consumer.iface, &provider.iface);
    if c.name != p.name || c.major != p.major {
        return Err(format!("the consumer needs `{}`@{}, but the provider has `{}`@{}", c.name, c.major, p.name, p.major));
    }
    if c.members.len() > p.members.len() {
        let m = &c.members[p.members.len()];
        return Err(format!("`{}` of the provider has no member `{}`; it is an older version", p.name, m.name));
    }
    let ct: HashMap<&str, &TypeDecl> = consumer.types.iter().map(|t| (t.name.as_str(), t)).collect();
    let pt: HashMap<&str, &TypeDecl> = provider.types.iter().map(|t| (t.name.as_str(), t)).collect();
    let mut seen = HashSet::new();
    let mut todo: Vec<String> = Vec::new();
    let mut push = |text: &str, todo: &mut Vec<String>| {
        if let Ok(t) = xtype::parse(text) {
            let mut names = Vec::new();
            xtype::user_types(&t, &mut names);
            todo.extend(names.into_iter().filter(|n| seen.insert(n.clone())));
        }
    };
    for (a, b) in c.members.iter().zip(&p.members) {
        if !same_member(a, b) {
            return Err(format!("member `{}` differs: the consumer has {}, the provider has {}", a.name, show(a), show(b)));
        }
        for (_, t) in &a.params {
            push(t, &mut todo);
        }
        push(&a.ret, &mut todo);
    }
    // 只比较双方都有的部分；一方多出的字段用到的类型，另一方不会读到。
    while let Some(name) = todo.pop() {
        let (Some(a), Some(b)) = (ct.get(name.as_str()), pt.get(name.as_str())) else {
            return Err(format!("the interface description has no type `{name}`"));
        };
        match (&a.kind, &b.kind) {
            (TypeKind::Distinct { base: x }, TypeKind::Distinct { base: y }) => {
                if x != y {
                    return Err(format!("the underlying type of `{name}` differs: the consumer has {x}, the provider has {y}"));
                }
                push(x, &mut todo);
            }
            (TypeKind::Record { fields: x, .. }, TypeKind::Record { fields: y, .. }) => {
                fields(x, y, &format!("`{name}`"))?;
                x.iter().zip(y).for_each(|(f, _)| push(&f.ty, &mut todo));
            }
            (TypeKind::Choice { variants: x, .. }, TypeKind::Choice { variants: y, .. }) => {
                for (k, (v, w)) in x.iter().zip(y).enumerate() {
                    if v.name != w.name {
                        return Err(format!("case {} of `{name}` differs: the consumer has `{}`, the provider has `{}`", k + 1, v.name, w.name));
                    }
                    fields(&v.fields, &w.fields, &format!("case `{}` of `{name}`", v.name))?;
                    v.fields.iter().zip(&w.fields).for_each(|(f, _)| push(&f.ty, &mut todo));
                }
            }
            _ => return Err(format!("`{name}` is a different kind of type (record, choice, distinct type)")),
        }
    }
    Ok(())
}

/// 前面的字段名字和类型相同，多出来的都是 `Option`。
fn fields(c: &[FieldLayout], p: &[FieldLayout], what: &str) -> Result<(), String> {
    for (k, (x, y)) in c.iter().zip(p).enumerate() {
        if x.name != y.name || x.ty != y.ty {
            return Err(format!("field {} of {what} differs: the consumer has {}: {}, the provider has {}: {}", k + 1, x.name, x.ty, y.name, y.ty));
        }
    }
    let n = c.len().min(p.len());
    for (side, more) in [("the consumer", &c[n..]), ("the provider", &p[n..])] {
        for f in more {
            if !matches!(xtype::parse(&f.ty), Ok(XType::Named { name, .. }) if name == "Option") {
                return Err(format!("{what}: {side} has the extra field `{}: {}`, but an added field must be an Option", f.name, f.ty));
            }
        }
    }
    Ok(())
}

fn same_member(a: &IfaceMember, b: &IfaceMember) -> bool {
    a.kind == b.kind && a.name == b.name && a.params == b.params && a.ret == b.ret && a.pay == b.pay && a.fire == b.fire
}

fn show(m: &IfaceMember) -> String {
    let ps = m.params.iter().map(|(n, t)| format!("{n}: {t}")).collect::<Vec<_>>().join(", ");
    format!("{}({ps}) -> {}{}", m.name, m.ret, if m.fire { " uses fire" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "xir 0.2
unit \"s.Search\" library

type \"s.Hit\" record size 24 align 8 {
    title: \"String\" @0
    score: \"F64\" @16
}

type \"s.Err\" choice size 24 align 8 {
    not_ready
    bad(reason: \"String\" @8)
}

iface \"s.Search\" @1 remote {
    fn query(text: \"String\", limit: \"U8\") -> \"Result[List[s.Hit], s.Err]\"
}
";
    /// 记录加一个 Option 字段，选择加一个分支，接口加一个成员。
    const NEWER: &str = "xir 0.2
unit \"s.Search\" library

type \"s.Hit\" record size 48 align 8 {
    title: \"String\" @0
    score: \"F64\" @16
    note: \"Option[String]\" @24
}

type \"s.Err\" choice size 24 align 8 {
    not_ready
    bad(reason: \"String\" @8)
    busy
}

iface \"s.Search\" @1 remote {
    fn query(text: \"String\", limit: \"U8\") -> \"Result[List[s.Hit], s.Err]\"
    fn count() -> \"I64\"
}
";

    fn decl(s: &str) -> Decl {
        Decl::parse(s).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn text_round_trip() {
        assert_eq!(decl(BASE).text(), BASE);
        assert_eq!(decl(NEWER).text(), NEWER);
    }

    #[test]
    fn versions() {
        let (old, new) = (decl(BASE), decl(NEWER));
        assert_eq!(compatible(&old, &old), Ok(()));
        assert_eq!(compatible(&old, &new), Ok(()));
        assert!(compatible(&new, &old).unwrap_err().contains("has no member `count`"));
        let bad = |from: &str, to: &str| {
            assert!(BASE.contains(from));
            compatible(&old, &decl(&BASE.replace(from, to))).unwrap_err()
        };
        assert!(bad("score: \"F64\"", "score: \"I64\"").contains("field 2 of"));
        assert!(bad("    not_ready\n", "    later\n").contains("case 1 of"));
        assert!(bad("limit: \"U8\"", "limit: \"U16\"").contains("member `query` differs"));
        // 新字段不是 Option。
        let extra = BASE.replace("size 24 align 8 {\n    title", "size 32 align 8 {\n    title").replace("\"F64\" @16\n", "\"F64\" @16\n    rank: \"I64\" @24\n");
        assert!(compatible(&old, &decl(&extra)).unwrap_err().contains("an added field must be an Option"));
    }

    #[test]
    fn rejects() {
        let e = |s: &str| Decl::parse(s).unwrap_err();
        assert!(e(&BASE.replace(" remote", "")).contains("is not remote"));
        assert!(e(&BASE.replace("xir 0.2", "xir 0.1")).contains("must be a library unit of xir 0.2"));
        assert!(e(&BASE.replace("-> \"Result", "-> \"Preview[I64]\" uses pay\n    fn r() -> \"Result")).contains("X1015"));
        assert!(e(&format!("{BASE}\ndata @a = \"x\"\n")).contains("only a type table and one interface"));
        assert!(e(&"x".repeat(MAX_TEXT + 1)).contains("bytes"));
        // 很深的类型文本、很大的类型都只得到一个错误。
        let deep = format!("{}I64{}", "List[".repeat(9000), "]".repeat(9000));
        assert!(e(&BASE.replace("\"F64\"", &format!("\"{deep}\""))).contains("X1001"));
        // 每个类型的文本都不太深，但一个引用一个，连起来很深：不能用光栈。
        let mut chain = String::from("xir 0.2\nunit \"s.S\" library\n");
        let n = 150;
        for k in 0..n {
            let next = if k + 1 < n { format!("s.T{}", k + 1) } else { "I64".into() };
            chain += &format!("\ntype \"s.T{k}\" distinct \"{}{next}{}\"\n", "List[".repeat(60), "]".repeat(60));
        }
        chain += "\niface \"s.S\" @1 remote {\n    fn f() -> \"s.T0\"\n}\n";
        assert!(chain.len() < MAX_TEXT);
        // 深度限制只算同一段类型文本。跨声明的长链应能完整解析，末端的错误仍须检出。
        assert_eq!(Decl::parse(&chain).unwrap().types.len(), n);
        let chain = chain.replace("I64", "s.Missing");
        assert!(e(&chain).contains("X1010"));
    }
}
