//! 规范类型文本（3.4）与数据布局（第 3 节）。

use std::borrow::Cow;
use std::collections::HashMap;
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
    /// 区分类型之间有无法确定大小的循环。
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

/// 用显式的搜索栈求强连通分量。返回每个点是否在环上，以及出栈次序（依赖在前）。
fn components(edges: &[Vec<usize>]) -> (Vec<bool>, Vec<usize>) {
    let n = edges.len();
    let mut index = vec![0; n];
    let mut low = vec![0; n];
    let mut active = vec![false; n];
    let mut cyclic = vec![false; n];
    let mut stack = Vec::new();
    let mut frames = Vec::new();
    let mut order = Vec::with_capacity(n);
    let mut clock = 0;
    for start in 0..n {
        if index[start] != 0 {
            continue;
        }
        frames.push((start, 0));
        while let Some(&mut (v, ref mut next)) = frames.last_mut() {
            if index[v] == 0 {
                clock += 1;
                index[v] = clock;
                low[v] = clock;
                stack.push(v);
                active[v] = true;
            }
            if let Some(&w) = edges[v].get(*next) {
                *next += 1;
                if index[w] == 0 {
                    frames.push((w, 0));
                } else if active[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            frames.pop();
            if let Some(&(parent, _)) = frames.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let cycle = stack.last() != Some(&v) || edges[v].contains(&v);
                loop {
                    let w = stack.pop().expect("component root is on the stack");
                    active[w] = false;
                    cyclic[w] = cycle;
                    order.push(w);
                    if w == v {
                        break;
                    }
                }
            }
        }
    }
    (cyclic, order)
}

fn unpreview(mut t: &XType) -> &XType {
    while let XType::Named { name, args } = t {
        if name != "Preview" || args.len() != 1 {
            break;
        }
        t = &args[0];
    }
    t
}

#[derive(Clone)]
struct Computed {
    table: HashMap<String, usize>,
    cache: Vec<Option<Result<Layout, LayoutErr>>>,
    /// 盒子指向的记录或选择。透明的区分类型也记在这里。
    boxed: Vec<Option<usize>>,
}

/// 一张类型表和算好的布局。建好以后不变，可以给多个线程一起用。
pub struct TypeTable {
    types: Vec<TypeDecl>,
    data: Computed,
}

impl TypeTable {
    pub fn new(types: Vec<TypeDecl>) -> Self {
        let mut layouts = Layouts::new(&types);
        layouts.prepare();
        let data = layouts.data.into_owned();
        Self { types, data }
    }

    pub fn types(&self) -> &[TypeDecl] {
        &self.types
    }

    pub fn layouts(&self) -> Layouts<'_> {
        Layouts { types: &self.types, data: Cow::Borrowed(&self.data), ready: true, check_elements: true, depth: 0 }
    }
}

/// 按类型表计算布局。用户类型的布局按字段重新计算，不采信类型表里写的大小。
pub struct Layouts<'a> {
    types: &'a [TypeDecl],
    data: Cow<'a, Computed>,
    ready: bool,
    check_elements: bool,
    depth: usize,
}

const MAX_EXPAND: usize = 512;

impl<'a> Layouts<'a> {
    pub fn new(types: &'a [TypeDecl]) -> Layouts<'a> {
        let mut table = HashMap::with_capacity(types.len());
        for (i, t) in types.iter().enumerate() {
            table.entry(t.name.clone()).or_insert(i);
        }
        let data = Computed { table, cache: vec![None; types.len()], boxed: vec![None; types.len()] };
        Layouts { types, data: Cow::Owned(data), ready: false, check_elements: false, depth: 0 }
    }

    pub fn decl(&self, name: &str) -> Option<&'a TypeDecl> {
        self.data.table.get(name).map(|&i| &self.types[i])
    }

    fn id(&self, t: &XType) -> Option<usize> {
        match t {
            XType::Named { name, args } if args.is_empty() => self.data.table.get(name.as_str()).copied(),
            XType::Named { .. } => self.data.table.get(t.to_string().as_str()).copied(),
            XType::Union(_) => None,
        }
    }

    fn prepare(&mut self) {
        if self.ready {
            return;
        }
        self.ready = true;
        let n = self.types.len();
        let mut edges = vec![Vec::new(); n];
        let mut aliases = vec![None; n];
        for (i, decl) in self.types.iter().enumerate() {
            let mut add = |text: &str| {
                // 无效的文本仍由实际求布局时报告，不妨碍无关的类型。
                let Ok(t) = parse(text) else { return };
                if matches!(decl.kind, TypeKind::Distinct { .. }) {
                    aliases[i] = self.id(unpreview(&t));
                }
                let mut todo = vec![&t];
                while let Some(at) = todo.pop() {
                    match at {
                        XType::Union(ms) => todo.extend(ms),
                        XType::Named { name, args } if matches!(name.as_str(), "Option" | "Result" | "Preview") => todo.extend(args),
                        XType::Named { name, .. } if !is_builtin(name) => {
                            if let Some(j) = self.id(at) {
                                edges[i].push(j);
                            }
                        }
                        XType::Named { .. } => {}
                    }
                }
            };
            match &decl.kind {
                TypeKind::Distinct { base } => add(base),
                TypeKind::Record { fields, .. } => fields.iter().for_each(|f| add(&f.ty)),
                TypeKind::Choice { variants, .. } => variants.iter().flat_map(|v| &v.fields).for_each(|f| add(&f.ty)),
            }
        }
        let (cyclic, _) = components(&edges);
        for (i, d) in self.types.iter().enumerate() {
            if cyclic[i] && !matches!(d.kind, TypeKind::Distinct { .. }) {
                self.data.to_mut().boxed[i] = Some(i);
            }
        }
        // 只删掉指向递归记录、选择的边就足够了。其余记录、选择本来就不在环上，
        // 保留它们可以同时得到求布局的次序，避免沿很长的声明链递归调用。
        for row in &mut edges {
            row.retain(|&j| self.data.boxed[j].is_none());
        }
        let (bad, order) = components(&edges);
        for &i in &order {
            if bad[i] {
                self.data.to_mut().cache[i] = Some(Err(LayoutErr::Cycle(self.types[i].name.clone())));
            } else if let Some(j) = aliases[i] {
                self.data.to_mut().boxed[i] = self.data.boxed[j];
            }
        }
        // 先只排值本身。列表和映射只放表头指针，元素的布局不参与这一步。
        for i in order {
            if !bad[i] && self.data.boxed[i].is_none_or(|j| j == i) {
                self.data.to_mut().cache[i] = Some(self.expected_offsets(&self.types[i]).map(|(layout, _)| layout));
            }
        }
        // 再用同一份结果检查每个声明的间接引用。整遍结束才记错，避免依赖声明次序。
        self.check_elements = true;
        let mut errors = Vec::new();
        for (i, decl) in self.types.iter().enumerate() {
            if let Err(e) = self.expected_offsets(decl) {
                if !bad[i] {
                    errors.push((i, e));
                }
            }
        }
        for (i, err) in errors {
            self.data.to_mut().cache[i] = Some(Err(err));
        }
    }

    /// 放进字段或带标签的值时实际占用的布局，以及是否只放一个指针。
    pub fn part(&mut self, t: &XType) -> Result<(Layout, bool), LayoutErr> {
        self.prepare();
        if self.id(unpreview(t)).is_some_and(|i| self.data.boxed[i].is_some()) {
            return Ok((Layout::new(8, 8), true));
        }
        Ok((self.of(t)?, false))
    }

    fn field(&mut self, text: &str) -> Result<Layout, LayoutErr> {
        let t = parse(text).map_err(LayoutErr::Bad)?;
        self.part(&t).map(|(l, _)| l)
    }

    /// 类型文本的布局。
    pub fn of_text(&mut self, text: &str) -> Result<Layout, LayoutErr> {
        let t = parse(text).map_err(LayoutErr::Bad)?;
        self.of(&t)
    }

    pub fn of(&mut self, t: &XType) -> Result<Layout, LayoutErr> {
        self.prepare();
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
                    ls.push(self.part(m)?.0);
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
                            let l = self.part(&args[0])?.0;
                            Ok(tagged(&[Layout::new(0, 1), l]).1)
                        }
                        _ => {
                            let a = self.part(&args[0])?.0;
                            let b = self.part(&args[1])?.0;
                            Ok(tagged(&[a, b]).1)
                        }
                    };
                }
                let i = self.id(t).ok_or_else(|| LayoutErr::Missing(t.to_string()))?;
                let root = self.data.boxed[i].unwrap_or(i);
                self.user(root)
            }
        }
    }

    fn user(&self, i: usize) -> Result<Layout, LayoutErr> {
        self.data.cache[i].clone().unwrap_or_else(|| Err(LayoutErr::Cycle(self.types[i].name.clone())))
    }

    fn check_elem(&mut self, t: &XType) -> Result<(), LayoutErr> {
        if self.check_elements {
            self.of(t)?;
        }
        Ok(())
    }

    /// 按规则算出一个类型声明应有的偏移：记录返回各字段的偏移；
    /// 选择返回每个分支各字段（从值的开头算起）的偏移。
    pub fn expected_offsets(&mut self, decl: &TypeDecl) -> Result<(Layout, Vec<Vec<u64>>), LayoutErr> {
        self.prepare();
        match &decl.kind {
            TypeKind::Distinct { base } => Ok((self.of_text(base)?, Vec::new())),
            TypeKind::Record { fields, .. } => {
                let mut ls = Vec::new();
                for f in fields {
                    ls.push(self.field(&f.ty)?);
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
                        fs.push(self.field(&f.ty)?);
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

    use crate::ir::{FieldLayout, Variant};

    fn fields(types: &[&str]) -> Vec<FieldLayout> {
        types.iter().enumerate().map(|(i, t)| FieldLayout { name: i.to_string(), ty: t.to_string(), offset: 0 }).collect()
    }

    fn rec(name: &str, ts: &[&str]) -> TypeDecl {
        TypeDecl { name: name.into(), kind: TypeKind::Record { size: 0, align: 1, fields: fields(ts) }, pos: Default::default() }
    }

    fn distinct(name: &str, base: &str) -> TypeDecl {
        TypeDecl { name: name.into(), kind: TypeKind::Distinct { base: base.into() }, pos: Default::default() }
    }

    #[test]
    fn shared_layouts_match_fresh_layouts() {
        let table = TypeTable::new(vec![
            rec("Node", &["I64", "Option[Node]"]), distinct("Link", "Node"),
            rec("Tree", &["List[Tree]"]), rec("Missing", &["Absent"]),
            distinct("A", "B"), distinct("B", "A"),
        ]);
        let mut fresh = Layouts::new(table.types());
        for decl in table.types() {
            let mut shared = table.layouts();
            assert_eq!(shared.decl(&decl.name), Some(decl));
            assert_eq!(shared.decl("Absent"), None);
            for ty in [decl.name.clone(), format!("Option[{}]", decl.name)] {
                let t = parse(&ty).unwrap();
                assert_eq!(shared.of(&t), fresh.of(&t));
                assert_eq!(shared.part(&t), fresh.part(&t));
                let wrapper = rec("Wrapper", &[&ty]);
                assert_eq!(shared.expected_offsets(&wrapper), fresh.expected_offsets(&wrapper));
            }
            assert_eq!(shared.expected_offsets(decl), fresh.expected_offsets(decl));
            assert!(matches!(shared.data, Cow::Borrowed(_)));
        }
    }

    #[test]
    fn boxed_parts() {
        let expr = TypeDecl {
            name: "Expr".into(),
            kind: TypeKind::Choice {
                size: 0, align: 1, variants: vec![
                    Variant { name: "num".into(), fields: fields(&["I64"]) },
                    Variant { name: "add".into(), fields: fields(&["Expr", "Expr"]) },
                ],
            },
            pos: Default::default(),
        };
        let ts = [
            rec("Node", &["I64", "Option[Node]"]), expr, rec("Doc", &["Expr", "String"]),
            rec("Box_Node", &["Node"]), rec("A", &["B"]), rec("B", &["A"]),
            rec("C", &["D"]), rec("D", &["E"]), rec("E", &["C"]),
            rec("F", &["G"]), distinct("G", "Preview[F]"),
            rec("Nested", &["Option[Option[Nested]]"]), rec("Fallible", &["Result[Fallible, RangeErr]"]),
            rec("Indirect", &["List[Indirect]", "Map[I64, Indirect]"]),
            rec("Union", &["Result[I64, Union | RangeErr]"]),
            rec("Via", &["Link"]), distinct("Link", "Option[Via]"),
        ];
        let mut l = Layouts::new(&ts);
        let full = Layout::new(24, 8);
        let ptr = Layout::new(8, 8);
        assert_eq!(l.expected_offsets(&ts[0]), Ok((full, vec![vec![0, 8]])));
        assert_eq!(l.expected_offsets(&ts[1]), Ok((full, vec![vec![8], vec![8, 16]])));
        assert_eq!(l.expected_offsets(&ts[2]), Ok((full, vec![vec![0, 8]])));
        assert_eq!(l.expected_offsets(&ts[3]), Ok((ptr, vec![vec![0]])));
        assert_eq!(l.of_text("List[Node]"), Ok(ptr));
        assert_eq!(l.of_text("Node"), Ok(full));
        for name in ["Node", "Expr", "A", "B", "C", "D", "E", "F", "G", "Preview[G]", "Nested", "Fallible", "Union", "Via"] {
            assert_eq!(l.part(&parse(name).unwrap()), Ok((ptr, true)), "{name}");
        }
        for (name, size) in [("Doc", 24), ("Box_Node", 8), ("Option[Node]", 16), ("Link", 16), ("Indirect", 16)] {
            assert_eq!(l.part(&parse(name).unwrap()), Ok((Layout::new(size, 8), false)), "{name}");
        }
        assert_eq!(l.of_text("Nested"), Ok(full));
        assert_eq!(l.of_text("Union"), Ok(full));
        assert_eq!(l.of_text("Fallible"), Ok(Layout::new(16, 8)));
    }

    #[test]
    fn indirect_back_edge() {
        let mut ts = [rec("A", &["B"]), rec("B", &["List[A]"])];
        for _ in 0..2 {
            let mut l = Layouts::new(&ts);
            assert_eq!(l.part(&parse("A").unwrap()), Ok((Layout::new(8, 8), false)));
            assert_eq!(l.part(&parse("B").unwrap()), Ok((Layout::new(8, 8), false)));
            ts.reverse();
        }
    }

    #[test]
    fn distinct_cycles() {
        let ts = [distinct("A", "Option[A]"), distinct("D", "Result[D, R]"), rec("R", &["D"])];
        let mut l = Layouts::new(&ts);
        for name in ["A", "D"] {
            assert_eq!(l.of_text(name), Err(LayoutErr::Cycle(name.into())));
        }
        assert_eq!(l.of_text("R"), Err(LayoutErr::Cycle("D".into())));
    }

    #[test]
    fn long_chain_and_ring() {
        std::thread::Builder::new().stack_size(1024 * 1024).spawn(|| {
            let mut ts: Vec<_> = (0..100_000).map(|i| rec(&format!("T{i}"), &[&format!("T{}", i + 1)])).collect();
            for last in ["I64", "T0"] {
                ts[99_999] = rec("T99999", &[last]);
                let start = std::time::Instant::now();
                let mut l = Layouts::new(&ts);
                assert_eq!(l.of_text("T0"), Ok(Layout::new(8, 8)));
                assert_eq!(l.part(&parse("T0").unwrap()), Ok((Layout::new(8, 8), last == "T0")));
                eprintln!("100000 -> {last}: {:?}", start.elapsed());
            }
        }).unwrap().join().unwrap();
    }

    // 每种图正、反两种顺序各算一次。只计布局时间，机器忙时不按挂钟误判。
    fn check_indirect(mut ts: Vec<TypeDecl>, size: impl Fn(&str) -> u64) {
        for reverse in [false, true] {
            let start = std::time::Instant::now();
            let mut l = Layouts::new(&ts);
            l.prepare();
            eprintln!("{} declarations, reversed={reverse}: {:?}", ts.len(), start.elapsed());
            for (i, decl) in ts.iter().enumerate() {
                assert_eq!(l.data.boxed[i], None);
                assert_eq!(l.of_text(&decl.name), Ok(Layout::new(size(&decl.name), 8)));
            }
            ts.reverse();
        }
    }

    #[test]
    fn indirect_graphs() {
        std::thread::Builder::new().stack_size(1024 * 1024).spawn(|| {
            let refs: Vec<_> = (0..200).map(|i| format!("List[A{i}]")).collect();
            let mut ts = vec![rec("Root", &refs.iter().map(String::as_str).collect::<Vec<_>>())];
            for i in 0..refs.len() {
                let mut fields: Vec<_> = refs.iter().enumerate().filter(|(j, _)| i != *j).map(|(_, s)| s.as_str()).collect();
                fields.push("Root");
                ts.push(rec(&format!("A{i}"), &fields));
            }
            check_indirect(ts, |name| if name == "Root" { 1600 } else { 199 * 8 + 1600 });

            let mut ts = vec![rec("Root", &["List[A0]"])];
            for i in 0..10_000 {
                let next = format!("List[A{}]", (i + 1) % 10_000);
                ts.push(rec(&format!("A{i}"), &[&next, &next, "Root"]));
            }
            check_indirect(ts, |name| if name == "Root" { 8 } else { 24 });

            let ts = (0..100_000).map(|i| {
                let next = if i == 99_999 { "List[I64]".into() } else { format!("List[A{}]", i + 1) };
                rec(&format!("A{i}"), &[&next])
            }).collect();
            check_indirect(ts, |_| 8);
        }).unwrap().join().unwrap();
    }

    #[test]
    fn indirect_errors() {
        let mut ts = [rec("A", &["List[B]"]), rec("B", &["List[Absent]"]), rec("C", &["Map[I64, D]"]),
            distinct("D", "Option[D]"), rec("Valid", &["List[Valid]"])];
        for _ in 0..2 {
            let mut l = Layouts::new(&ts);
            assert_eq!(l.of_text("B"), Err(LayoutErr::Missing("Absent".into())));
            assert_eq!(l.of_text("C"), Err(LayoutErr::Cycle("D".into())));
            assert_eq!(l.of_text("A"), Ok(Layout::new(8, 8)));
            assert_eq!(l.of_text("Valid"), Ok(Layout::new(8, 8)));
            ts.reverse();
        }
    }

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
