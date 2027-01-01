//! 规范类型文本（3.4）与数据布局（第 3 节）。

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::ir::{TypeDecl, TypeKind};

/// 解析后的 X 类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XType {
    Named { name: String, args: Vec<XType> },
    /// 错误的并集，只出现在 `Result` 的第二个参数里。
    Union(Vec<XType>),
}

impl fmt::Display for XType {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            XType::Named { name, args } => {
                f.write_str(name)?;
                if !args.is_empty() {
                    f.write_str("[")?;
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            f.write_str(", ")?;
                        }
                        write!(f, "{a}")?;
                    }
                    f.write_str("]")?;
                }
                Ok(())
            }
            XType::Union(ms) => {
                for (i, m) in ms.iter().enumerate() {
                    if i > 0 {
                        f.write_str(" | ")?;
                    }
                    write!(f, "{m}")?;
                }
                Ok(())
            }
        }
    }
}

/// 解析类型文本。容忍多余的空格；是否是规范写法由 [`canonical`] 判断。
pub fn parse(s: &str) -> Result<XType, String> {
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    let t = union(&cs, &mut i, 0)?;
    skip_ws(&cs, &mut i);
    if i != cs.len() {
        return Err(format!("type `{s}` has extra text at character {}", i + 1));
    }
    Ok(t)
}

fn skip_ws(cs: &[char], i: &mut usize) {
    while *i < cs.len() && cs[*i] == ' ' {
        *i += 1;
    }
}

/// 类型文本最多嵌套多少层。描述可能来自别的机器（remote.md），不能让它用光栈。
const MAX_NEST: usize = 64;

fn union(cs: &[char], i: &mut usize, depth: usize) -> Result<XType, String> {
    if depth > MAX_NEST {
        return Err(format!("nested too deeply, at most {MAX_NEST} levels are allowed"));
    }
    let mut ms = vec![atom(cs, i, depth)?];
    loop {
        skip_ws(cs, i);
        if *i < cs.len() && cs[*i] == '|' {
            *i += 1;
            ms.push(atom(cs, i, depth)?);
        } else {
            break;
        }
    }
    Ok(if ms.len() == 1 { ms.pop().expect("just pushed one") } else { XType::Union(ms) })
}

fn atom(cs: &[char], i: &mut usize, depth: usize) -> Result<XType, String> {
    skip_ws(cs, i);
    let start = *i;
    while *i < cs.len() && (cs[*i].is_ascii_alphanumeric() || cs[*i] == '_' || cs[*i] == '.') {
        *i += 1;
    }
    let name: String = cs[start..*i].iter().collect();
    // 模块全名的段可以数字开头（单文件模块 `001_2d_case`，3.4），最后一段的类型名不行。
    let segs: Vec<&str> = name.split('.').collect();
    let ok = !name.is_empty()
        && segs.iter().all(|seg| !seg.is_empty())
        && segs.last().and_then(|seg| seg.chars().next()).is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if !ok {
        return Err(if name.is_empty() { "the type name is missing".into() } else { format!("`{name}` is not a type name") });
    }
    let mut args = Vec::new();
    skip_ws(cs, i);
    if *i < cs.len() && cs[*i] == '[' {
        *i += 1;
        loop {
            args.push(union(cs, i, depth + 1)?);
            skip_ws(cs, i);
            match cs.get(*i) {
                Some(',') => *i += 1,
                Some(']') => {
                    *i += 1;
                    break;
                }
                _ => return Err(format!("missing `]` after `{name}[`")),
            }
        }
    }
    Ok(XType::Named { name, args })
}

/// 规范写法：并集只出现在 `Result` 的错误部分，成员去重、按文本排序。
pub fn canonical(t: &XType) -> Result<XType, String> {
    fn go(t: &XType, union_ok: bool) -> Result<XType, String> {
        match t {
            XType::Named { name, args } => {
                let mut out = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    out.push(go(a, name == "Result" && i == 1)?);
                }
                Ok(XType::Named { name: name.clone(), args: out })
            }
            XType::Union(ms) => {
                if !union_ok {
                    return Err("`|` can only be used in the error part of a Result".into());
                }
                let mut out = Vec::new();
                for m in ms {
                    out.push(go(m, false)?);
                }
                out.sort_by_key(|m| m.to_string());
                out.dedup();
                Ok(if out.len() == 1 { out.pop().expect("at least one") } else { XType::Union(out) })
            }
        }
    }
    go(t, false)
}

/// 大小和对齐。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
}

impl Layout {
    pub const fn new(size: u64, align: u64) -> Layout {
        Layout { size, align }
    }
}

pub fn align_up(x: u64, a: u64) -> u64 {
    x.div_ceil(a).saturating_mul(a)
}

/// 记录的布局（3.2）：返回各字段的偏移和整体布局。
pub fn record(fields: &[Layout]) -> (Vec<u64>, Layout) {
    let mut off = 0;
    let mut align = 1;
    let mut offs = Vec::new();
    for f in fields {
        off = align_up(off, f.align);
        offs.push(off);
        off = off.saturating_add(f.size);
        align = align.max(f.align);
    }
    (offs, Layout::new(align_up(off, align), align))
}

/// 带标签的值的布局（3.3）：返回数据的起点 `P` 和整体布局。
pub fn tagged(payloads: &[Layout]) -> (u64, Layout) {
    let pa = payloads.iter().map(|l| l.align).max().unwrap_or(1);
    let p = align_up(4, pa);
    let align = pa.max(4);
    let max = payloads.iter().map(|l| l.size).max().unwrap_or(0);
    (p, Layout::new(align_up(p.saturating_add(max), align), align))
}

const SCALARS: &[(&str, Layout)] = &[
    ("Unit", Layout::new(0, 1)),
    ("Bool", Layout::new(1, 1)),
    ("I8", Layout::new(1, 1)),
    ("U8", Layout::new(1, 1)),
    ("I16", Layout::new(2, 2)),
    ("U16", Layout::new(2, 2)),
    ("I32", Layout::new(4, 4)),
    ("U32", Layout::new(4, 4)),
    ("I64", Layout::new(8, 8)),
    ("U64", Layout::new(8, 8)),
    ("F32", Layout::new(4, 4)),
    ("F64", Layout::new(8, 8)),
    ("Char", Layout::new(4, 4)),
    ("Duration", Layout::new(8, 8)),
    ("Tokens", Layout::new(8, 8)),
    ("String", Layout::new(16, 8)),
    ("Bytes", Layout::new(16, 8)),
    ("RangeErr", Layout::new(0, 1)),
    ("OverBudget", Layout::new(0, 1)),
];

/// 内置的带参数类型和参数个数。
const GENERIC: &[(&str, usize)] = &[("List", 1), ("Map", 2), ("Option", 1), ("Result", 2), ("Preview", 1)];

pub fn is_builtin(name: &str) -> bool {
    SCALARS.iter().any(|(n, _)| *n == name) || GENERIC.iter().any(|(n, _)| *n == name)
}

/// 布局出错的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutErr {
    /// 类型表里没有这个类型。
    Missing(String),
    /// 类型参数个数不对等写法问题。
    Bad(String),
    /// 类型直接或间接包含自己。
    Cycle(String),
}

impl fmt::Display for LayoutErr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            LayoutErr::Missing(n) => write!(f, "the type table has no `{n}`"),
            LayoutErr::Bad(m) => f.write_str(m),
            LayoutErr::Cycle(n) => write!(f, "type `{n}` contains itself, directly or through others, so its size cannot be known"),
        }
    }
}

/// 按类型表计算布局。用户类型的布局按字段重新计算，不采信类型表里写的大小（是否一致由校验检查）。
pub struct Layouts<'a> {
    table: HashMap<&'a str, &'a TypeDecl>,
    cache: HashMap<String, Layout>,
    visiting: HashSet<String>,
    /// 正在展开的层数。
    depth: usize,
}

/// 计算布局时最多展开多少层（类型套类型，连同经类型表的引用）。类型表可能来自别的机器（remote.md）。
const MAX_EXPAND: usize = 512;

impl<'a> Layouts<'a> {
    pub fn new(types: &'a [TypeDecl]) -> Layouts<'a> {
        let mut table = HashMap::new();
        for t in types {
            table.entry(t.name.as_str()).or_insert(t);
        }
        Layouts { table, cache: HashMap::new(), visiting: HashSet::new(), depth: 0 }
    }

    /// 类型文本的布局。
    pub fn of_text(&mut self, text: &str) -> Result<Layout, LayoutErr> {
        let t = parse(text).map_err(LayoutErr::Bad)?;
        self.of(&t)
    }

    pub fn of(&mut self, t: &XType) -> Result<Layout, LayoutErr> {
        if self.depth >= MAX_EXPAND {
            return Err(LayoutErr::Bad(format!("types are nested more than {MAX_EXPAND} levels deep")));
        }
        self.depth += 1;
        let r = self.expand(t);
        self.depth -= 1;
        r
    }

    fn expand(&mut self, t: &XType) -> Result<Layout, LayoutErr> {
        match t {
            XType::Union(ms) => {
                let mut ls = Vec::new();
                for m in ms {
                    ls.push(self.of(m)?);
                }
                Ok(tagged(&ls).1)
            }
            XType::Named { name, args } => {
                if let Some((_, l)) = SCALARS.iter().find(|(n, _)| n == name) {
                    if !args.is_empty() {
                        return Err(LayoutErr::Bad(format!("`{name}` takes no type arguments")));
                    }
                    return Ok(*l);
                }
                if let Some((_, want)) = GENERIC.iter().find(|(n, _)| n == name) {
                    if args.len() != *want {
                        return Err(LayoutErr::Bad(format!("`{name}` needs {}, but has {} here", x_syntax::many(*want, "type argument"), args.len())));
                    }
                    return match name.as_str() {
                        "List" | "Map" => {
                            for a in args {
                                // 元素放在别处，但类型本身要能布局。
                                self.check_elem(a)?;
                            }
                            Ok(Layout::new(8, 8))
                        }
                        "Preview" => self.of(&args[0]),
                        "Option" => {
                            let l = self.of(&args[0])?;
                            Ok(tagged(&[Layout::new(0, 1), l]).1)
                        }
                        _ => {
                            let a = self.of(&args[0])?;
                            let b = self.of(&args[1])?;
                            Ok(tagged(&[a, b]).1)
                        }
                    };
                }
                let key = t.to_string();
                if let Some(l) = self.cache.get(&key) {
                    return Ok(*l);
                }
                if !self.visiting.insert(key.clone()) {
                    return Err(LayoutErr::Cycle(key));
                }
                let r = self.user(&key);
                self.visiting.remove(&key);
                let l = r?;
                self.cache.insert(key, l);
                Ok(l)
            }
        }
    }

    /// `List`、`Map` 的元素：经指针间接存放，允许递归引用自己。
    fn check_elem(&mut self, t: &XType) -> Result<(), LayoutErr> {
        if let XType::Named { .. } = t {
            if self.visiting.contains(&t.to_string()) {
                return Ok(());
            }
        }
        self.of(t).map(|_| ())
    }

    fn user(&mut self, key: &str) -> Result<Layout, LayoutErr> {
        let Some(decl) = self.table.get(key).copied() else {
            return Err(LayoutErr::Missing(key.to_string()));
        };
        match &decl.kind {
            TypeKind::Distinct { base } => self.of_text(base),
            TypeKind::Record { fields, .. } => {
                let mut ls = Vec::new();
                for f in fields {
                    ls.push(self.of_text(&f.ty)?);
                }
                Ok(record(&ls).1)
            }
            TypeKind::Choice { variants, .. } => {
                let mut ls = Vec::new();
                for v in variants {
                    let mut fs = Vec::new();
                    for f in &v.fields {
                        fs.push(self.of_text(&f.ty)?);
                    }
                    ls.push(record(&fs).1);
                }
                Ok(tagged(&ls).1)
            }
        }
    }

    /// 按规则算出一个类型声明应有的偏移：记录返回各字段的偏移；
    /// 选择返回每个分支各字段（从值的开头算起）的偏移。
    pub fn expected_offsets(&mut self, decl: &TypeDecl) -> Result<(Layout, Vec<Vec<u64>>), LayoutErr> {
        match &decl.kind {
            TypeKind::Distinct { base } => Ok((self.of_text(base)?, Vec::new())),
            TypeKind::Record { fields, .. } => {
                let mut ls = Vec::new();
                for f in fields {
                    ls.push(self.of_text(&f.ty)?);
                }
                let (offs, l) = record(&ls);
                Ok((l, vec![offs]))
            }
            TypeKind::Choice { variants, .. } => {
                let mut recs = Vec::new();
                let mut payloads = Vec::new();
                for v in variants {
                    let mut fs = Vec::new();
                    for f in &v.fields {
                        fs.push(self.of_text(&f.ty)?);
                    }
                    let (offs, l) = record(&fs);
                    recs.push(offs);
                    payloads.push(l);
                }
                let (p, l) = tagged(&payloads);
                Ok((l, recs.into_iter().map(|offs| offs.into_iter().map(|o| o.saturating_add(p)).collect()).collect()))
            }
        }
    }
}

/// 类型文本里引用的全部用户类型（规范文本），用来检查类型表是否齐全。
pub fn user_types(t: &XType, out: &mut Vec<String>) {
    match t {
        XType::Union(ms) => {
            for m in ms {
                user_types(m, out);
            }
        }
        XType::Named { name, args } => {
            if !is_builtin(name) {
                out.push(t.to_string());
            }
            for a in args {
                user_types(a, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_union() {
        let t = parse("Result[String,  photo_tools.AskErr|OverBudget ]").unwrap();
        assert_eq!(canonical(&t).unwrap().to_string(), "Result[String, OverBudget | photo_tools.AskErr]");
        assert!(canonical(&parse("List[A | B]").unwrap()).is_err());
    }

    #[test]
    fn builtin_layouts() {
        let mut l = Layouts::new(&[]);
        assert_eq!(l.of_text("Option[U8]").unwrap(), Layout::new(8, 4));
        assert_eq!(l.of_text("Result[String, RangeErr]").unwrap(), Layout::new(24, 8));
        assert_eq!(l.of_text("Option[Unit]").unwrap(), Layout::new(4, 4));
        assert_eq!(l.of_text("Preview[I16]").unwrap(), Layout::new(2, 2));
        assert!(matches!(l.of_text("a.B"), Err(LayoutErr::Missing(_))));
        assert!(matches!(l.of_text("List[I64, I64]"), Err(LayoutErr::Bad(_))));
    }
}
