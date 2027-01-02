//! 太大的类型和常量（X0329，spec/types.md 1.6）。
//!
//! 一层套一层、每层用两次的写法，大小按 2 的次方涨：二十几层就要检查、编译很久，四十层的一个值要占 1 TB。
//! 这里给它们定上限，都在检查时报，后面的降级不用再管：
//!
//! - 一个值直接占的字节数（[`MAX_VALUE`]），和一层层拆开以后有多少部分（[`MAX_PARTS`]）；
//! - 推断出来的类型写出来有多长、套多少层（[`MAX_TERMS`]、[`MAX_DEPTH`]）；
//! - 泛型函数按实际类型展开以后的上面两项，以及一个函数展开成多少种（[`MAX_INSTANCES`]）；
//! - 把别的常量代进去以后，一个常量的式子有多长（[`MAX_CONST`]）。
//!
//! 只在第一次超过的那一层报，外面几层不再报。

use super::*;

/// 一个值直接占的字节数。`String`、`List`、`Map` 的内容放在别处，不算。
pub const MAX_VALUE: u64 = 64 * 1024;
/// 一个值一层层拆开以后有多少部分，选择的每个分支都算。`List`、`Map` 里面的不算。
/// 分支再多也不占地方，但是复制、比较、放掉这个值的代码要把每一部分都写出来。
const MAX_PARTS: u64 = 10_000;
/// 一个类型写出来有多少项：`Pair[I64, List[I64]]` 是 4 项。
const MAX_TERMS: usize = 1000;
/// 一个类型套多少层。XIR 的类型文本最多 64 层，留几层给降级自己加上去的。
const MAX_DEPTH: usize = 50;
/// 一个常量里用到的别的常量，代进去以后一共有多少个式子。常量在用到的地方现算。
const MAX_CONST: u64 = 100_000;
/// 一个泛型函数最多展开成多少种。
const MAX_INSTANCES: usize = 10_000;

/// 泛型只传递“能否构造”一位，避免展开 N[List[T]] 一类的实参。
type MakeKey = (TypeId, Vec<bool>);

#[derive(Default)]
struct Make {
    ready: HashSet<MakeKey>,
    needs: HashMap<MakeKey, HashSet<MakeKey>>,
    todo: Vec<MakeKey>,
    counts: HashMap<TypeId, usize>,
}

impl Make {
    fn possible(&mut self, t: &Ty, caller: &MakeKey) -> bool {
        match t {
            Ty::Never => false, // 本次计算中代表不可构造的参数。
            Ty::Res(a, b) => self.possible(a, caller) || self.possible(b, caller),
            Ty::Union(xs) => xs.iter().any(|x| self.possible(x, caller)),
            Ty::Preview(x) => self.possible(x, caller),
            Ty::Adt(id, args) => {
                let key = (id.clone(), args.iter().map(|x| self.possible(x, caller)).collect());
                if self.ready.contains(&key) { return true }
                self.needs.entry(key.clone()).or_insert_with(|| {
                    *self.counts.entry(id.clone()).or_default() += 1;
                    self.todo.push(key);
                    HashSet::new()
                }).insert(caller.clone());
                false
            }
            _ => true, // 空容器和 none 不需要内部的值。
        }
    }

    fn solve(&mut self, fx: &mut Fx, root: &Ty) -> Option<bool> {
        let Ty::Adt(id, args) = root else { return Some(true) };
        let first = (id.clone(), vec![true; args.len()]);
        if self.ready.contains(&first) { return Some(true) }
        if self.needs.contains_key(&first) { return Some(false) }
        self.needs.insert(first.clone(), HashSet::new());
        *self.counts.entry(id.clone()).or_default() += 1;
        self.todo.push(first.clone());
        while let Some(key) = self.todo.pop() {
            if self.counts.get(&key.0).is_some_and(|n| *n > MAX_INSTANCES) { return None }
            if self.ready.contains(&key) { continue }
            let args: Vec<_> = key.1.iter().map(|&b| if b { Ty::Unit } else { Ty::Never }).collect();
            let ok = match fx.adt_kind(&key.0) {
                Some(DefKind::Record) => fx.record_fields(&key.0, &args)?.iter().all(|(_, t)| self.possible(t, &key)),
                Some(DefKind::Choice) => fx.variants(&key.0, &args)?.iter().any(|(_, fs)| {
                    fs.iter().flatten().all(|(_, t)| self.possible(t, &key))
                }),
                Some(DefKind::Distinct) => self.possible(&fx.distinct_base(&key.0)?, &key),
                _ => true,
            };
            if ok {
                self.todo.extend(self.needs.remove(&key).unwrap_or_default());
                self.ready.insert(key);
            }
        }
        Some(self.ready.contains(&first))
    }
}

/// 算过的类型大小，整个检查共用。
#[derive(Default)]
pub struct Sizes {
    /// `None`：正在算。
    of: HashMap<Ty, Option<Size>>,
    /// 正在算的，后一个直接放在前一个里面。
    doing: Vec<Ty>,
    /// 值里面直接放着自己的（X0326）。
    rings: HashSet<TypeId>,
    boxed: HashMap<Ty, bool>,
    make: Make,
}

/// 大小和对齐，规则同 spec/xir.md 第 3 节；以及拆开以后有多少部分。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    bytes: u64,
    align: u64,
    parts: u64,
}

const NOTHING: Size = Size { bytes: 0, align: 1, parts: 1 };

impl Size {
    fn too_big(&self) -> bool {
        self.bytes > MAX_VALUE || self.parts > MAX_PARTS
    }

    /// 写进诊断里：什么太大了。
    fn why(&self) -> String {
        if self.bytes > MAX_VALUE {
            format!(" takes {} bytes per value, which is too large (at most {MAX_VALUE})", self.bytes)
        } else {
            format!(" has {} parts per value, which is too many (at most {MAX_PARTS})", self.parts)
        }
    }
}

fn scalar(bytes: u64) -> Size {
    Size { bytes, align: bytes, parts: 1 }
}

fn parts(of: &[Size]) -> u64 {
    of.iter().fold(1, |n, s| n.saturating_add(s.parts))
}

fn align_up(x: u64, a: u64) -> u64 {
    x.div_ceil(a).saturating_mul(a)
}

fn record(fields: &[Size]) -> Size {
    let align = fields.iter().map(|f| f.align).max().unwrap_or(1);
    let end = fields.iter().fold(0, |end, f| align_up(end, f.align).saturating_add(f.bytes));
    Size { bytes: align_up(end, align), align, parts: parts(fields) }
}

/// 几个分支里的一个，前面是 4 个字节的标签。
fn tagged(variants: &[Size]) -> Size {
    let inner = variants.iter().map(|v| v.align).max().unwrap_or(1);
    let align = inner.max(4);
    let most = variants.iter().map(|v| v.bytes).max().unwrap_or(0);
    Size { bytes: align_up(align_up(4, inner).saturating_add(most), align), align, parts: parts(variants) }
}

/// 一个类型写出来有多长、套多少层。超过上限就不再往下数。
#[derive(Default, Clone, Copy)]
struct Span {
    terms: usize,
    depth: usize,
    /// 还有没推断出来的部分。
    open: bool,
}

impl Span {
    fn too_long(&self) -> bool {
        self.terms > MAX_TERMS || self.depth > MAX_DEPTH
    }

    /// `inf`：推断出来的变量；`args`：泛型参数各是什么，没有写的算一项。
    fn add(&mut self, inf: &Infer, args: &HashMap<String, Span>, t: &Ty, depth: usize) {
        self.terms += 1;
        self.depth = self.depth.max(depth);
        if self.too_long() {
            return;
        }
        match t {
            Ty::Var(i) => match inf.bound(*i) {
                Some(x) => {
                    self.terms -= 1;
                    self.add(inf, args, x, depth);
                }
                None => self.open = true,
            },
            Ty::List(a) | Ty::Opt(a) | Ty::Preview(a) | Ty::Range(a) => self.add(inf, args, a, depth + 1),
            Ty::Map(a, b) | Ty::Res(a, b) => {
                self.add(inf, args, a, depth + 1);
                self.add(inf, args, b, depth + 1);
            }
            Ty::Union(xs) => xs.iter().for_each(|x| self.add(inf, args, x, depth)),
            Ty::Adt(_, xs) => xs.iter().for_each(|x| self.add(inf, args, x, depth + 1)),
            Ty::Func(ps, r) => {
                ps.iter().for_each(|x| self.add(inf, args, x, depth + 1));
                self.add(inf, args, r, depth + 1);
            }
            Ty::Anon(fs) => fs.iter().for_each(|(_, x)| self.add(inf, args, x, depth + 1)),
            Ty::Param(n) => {
                if let Some(s) = args.get(n) {
                    self.terms += s.terms - 1;
                    self.depth = self.depth.max(depth + s.depth - 1);
                }
            }
            _ => {}
        }
    }
}

/// 写进诊断里的类型：太长的不写。
fn shown(t: &Ty) -> String {
    let s = t.to_string();
    if s.chars().count() <= 60 {
        format!("`{s}`")
    } else {
        "this type".into()
    }
}

const SMALLER: &str = "put the large part in a `List`: the contents of a list are stored elsewhere and do not count";

const NAMED: &str = "declare a record, put the intermediate result in it and pass that on: the name of a record counts as one item";

fn too_long(what: &str) -> String {
    format!("{what} is too long: more than {MAX_TERMS} items when written out, or nested more than {MAX_DEPTH} levels")
}

impl<'c, 'w> Fx<'c, 'w> {
    pub(super) fn oversized_type(&self, t: &Ty) -> bool {
        self.span(t).too_long()
    }

    fn span(&self, t: &Ty) -> Span {
        self.span_with(&HashMap::new(), t)
    }

    /// 把泛型参数换成实际类型以后的长度。不真的换：换出来的可能很长。
    fn span_with(&self, args: &HashMap<String, Span>, t: &Ty) -> Span {
        let mut s = Span::default();
        s.add(&self.inf, args, t, 1);
        s
    }

    /// 只在作为字段或分支载荷时用。按实际类型判断，List 和 Map 截断路径（xir.md 3.3a）。
    pub(super) fn boxed(&mut self, t: &Ty) -> bool {
        let mut root = t.clone();
        let mut aliases = HashSet::new();
        loop {
            match root {
                Ty::Preview(x) => root = *x,
                Ty::Adt(ref id, _) if self.adt_kind(id) == Some(DefKind::Distinct) => {
                    if !aliases.insert(id.clone()) { return false }
                    root = self.distinct_base(id).unwrap_or_default();
                }
                Ty::Adt(..) => break,
                _ => return false,
            }
        }
        if let Some(&b) = self.cx.sizes.borrow().boxed.get(&root) {
            return b;
        }
        let mut todo = vec![root.clone()];
        let mut seen = HashSet::new();
        let mut boxed = false;
        while let Some(x) = todo.pop() {
            if x == root && !seen.is_empty() {
                boxed = true;
                break;
            }
            if !seen.insert(x.clone()) { continue }
            match x {
                Ty::Opt(a) | Ty::Preview(a) => todo.push(*a),
                Ty::Res(a, b) => todo.extend([*a, *b]),
                Ty::Union(xs) => todo.extend(xs),
                Ty::Adt(ref id, ref args) => {
                    if self.oversized_type(&x) || self.unfolds(&x).is_some() { continue }
                    match self.adt_kind(id) {
                        Some(DefKind::Distinct) => todo.extend(self.distinct_base(id)),
                        Some(DefKind::Record) => todo.extend(self.record_fields(id, args).unwrap_or_default().into_iter().map(|(_, t)| t)),
                        Some(DefKind::Choice) => todo.extend(self.variants(id, args).unwrap_or_default().into_iter().flat_map(|(_, fs)| fs.unwrap_or_default()).map(|(_, t)| t)),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        self.cx.sizes.borrow_mut().boxed.insert(root, boxed);
        boxed
    }

    fn part_size(&mut self, t: &Ty) -> Size {
        if self.boxed(t) { scalar(8) } else { self.size(t) }
    }

    /// 类型的大小。`t` 里不能有已经推断出来、还没代入的变量。
    fn size(&mut self, t: &Ty) -> Size {
        match t {
            Ty::Bool => return scalar(1),
            Ty::Int(k) => return scalar(u64::from(k.bits() / 8)),
            Ty::Float(FloatK::F32) | Ty::Char => return scalar(4),
            Ty::Float(FloatK::F64) | Ty::Duration | Ty::Tokens | Ty::Handle(_) | Ty::List(_) | Ty::Map(..) => return scalar(8),
            Ty::Str | Ty::Bytes => return Size { bytes: 16, align: 8, parts: 1 },
            Ty::Opt(_) | Ty::Res(..) | Ty::Union(_) | Ty::Preview(_) | Ty::Anon(_) | Ty::Adt(..) => {}
            _ => return NOTHING,
        }
        {
            let mut sizes = self.cx.sizes.borrow_mut();
            if let Some(s) = sizes.of.get(t) {
                if let Some(s) = s {
                    return *s;
                }
                let i = sizes.doing.iter().position(|d| d == t).unwrap_or(0);
                let ring: Vec<TypeId> = sizes.doing[i..].iter().filter_map(|d| if let Ty::Adt(id, _) = d { Some(id.clone()) } else { None }).collect();
                sizes.rings.extend(ring);
                return NOTHING;
            }
            sizes.of.insert(t.clone(), None);
            sizes.doing.push(t.clone());
        }
        let all = |me: &mut Self, ts: &[Ty]| ts.iter().map(|x| me.part_size(x)).collect::<Vec<Size>>();
        let s = match t {
            Ty::Opt(x) => tagged(&[NOTHING, self.part_size(x)]),
            Ty::Res(a, b) => tagged(&[self.part_size(a), self.part_size(b)]),
            Ty::Union(xs) => tagged(&all(self, xs)),
            Ty::Preview(x) => self.size(x),
            Ty::Anon(fs) => record(&fs.iter().map(|(_, x)| self.size(x)).collect::<Vec<Size>>()),
            // 泛型每一层都换一种参数时没有尽头（X0326）。
            Ty::Adt(..) if self.span(t).too_long() => NOTHING,
            Ty::Adt(id, args) => match self.adt_kind(id) {
                Some(DefKind::Record) => {
                    let fs: Vec<Ty> = self.record_fields(id, args).unwrap_or_default().into_iter().map(|(_, x)| x).collect();
                    record(&all(self, &fs))
                }
                Some(DefKind::Choice) => {
                    let mut vs = Vec::new();
                    for (_, fs) in self.variants(id, args).unwrap_or_default() {
                        let fs: Vec<Ty> = fs.unwrap_or_default().into_iter().map(|(_, x)| x).collect();
                        vs.push(record(&all(self, &fs)));
                    }
                    tagged(&vs)
                }
                Some(DefKind::Distinct) => self.distinct_base(id).map_or(NOTHING, |b| self.size(&b)),
                _ => NOTHING,
            },
            _ => NOTHING,
        };
        let mut sizes = self.cx.sizes.borrow_mut();
        sizes.doing.pop();
        sizes.of.insert(t.clone(), Some(s));
        s
    }

    fn too_big(&mut self, t: &Ty) -> bool {
        self.size(t).too_big()
    }

    /// 这个类型的值第一次超过上限：里面的各部分都还没有超过。返回它的大小。
    /// 不带类型参数的记录、选择、区分类型自己就超过的，在声明它的地方报，这里不算。
    fn first_too_big(&mut self, t: &Ty) -> Option<Size> {
        let inner: Vec<Ty> = match t {
            Ty::Opt(x) | Ty::Preview(x) => vec![(**x).clone()],
            Ty::Res(a, b) => vec![(**a).clone(), (**b).clone()],
            Ty::Union(xs) => xs.clone(),
            Ty::Anon(fs) => fs.iter().map(|(_, x)| x.clone()).collect(),
            Ty::Adt(_, args) if !args.is_empty() => args.clone(),
            _ => return None,
        };
        if !self.too_big(t) || inner.iter().any(|x| self.too_big(x)) {
            return None;
        }
        if let Ty::Adt(id, _) = t {
            let own = self.adt_generics(id).into_iter().map(Ty::Param).collect();
            if self.too_big(&Ty::Adt(id.clone(), own)) {
                return None;
            }
        }
        Some(self.size(t))
    }

    fn big_value(&mut self, t: &Ty, pos: Pos) {
        if let Some(n) = self.first_too_big(t) {
            if self.big.insert(t.clone()) {
                self.report(diag("X0329", pos, format!("{}{}", shown(t), n.why())).hint(SMALLER));
            }
        }
    }

    /// 类型太长。一个声明里只报第一处：后面的多半是它带出来的。
    fn long_type(&mut self, pos: Pos, hint: &str) {
        if self.long != Some(self.owner) {
            self.long = Some(self.owner);
            self.report(diag("X0329", pos, too_long("this type")).hint(hint));
        }
    }

    /// 源码里写出来的类型。
    pub(super) fn fit_written(&mut self, t: Ty, pos: Pos) -> Ty {
        if self.span(&t).too_long() {
            self.long_type(pos, NAMED);
            return Ty::Unknown;
        }
        self.big_value(&t, pos);
        t
    }

    /// 只找构造时必经的边，经过 Option、List 或 Map 的路径不构成这种环。
    fn required_cycle(&mut self, start: &TypeId, part: &Ty) -> bool {
        let mut todo = vec![part.clone()];
        let mut visited = HashSet::new();
        while let Some(t) = todo.pop() {
            match t {
                Ty::Adt(id, args) => {
                    if &id == start { return true }
                    todo.extend(args);
                    if !visited.insert(id.clone()) { continue }
                    let args = self.adt_generics(&id).into_iter().map(Ty::Param).collect::<Vec<_>>();
                    match self.adt_kind(&id) {
                        Some(DefKind::Record) => todo.extend(self.record_fields(&id, &args).unwrap_or_default().into_iter().map(|(_, t)| t)),
                        Some(DefKind::Choice) => todo.extend(self.variants(&id, &args).unwrap_or_default().into_iter().flat_map(|(_, fs)| fs.unwrap_or_default()).map(|(_, t)| t)),
                        Some(DefKind::Distinct) => todo.extend(self.distinct_base(&id)),
                        _ => {}
                    }
                }
                Ty::Preview(x) => todo.push(*x),
                Ty::Res(x, y) => todo.extend([*x, *y]),
                Ty::Union(xs) => todo.extend(xs),
                _ => {}
            }
        }
        false
    }

    /// 只有绕回自己的声明才报错，单纯用到了坏类型的不跟报。
    fn uninhabited<'p>(&mut self, name: &Ident, parts: &[Ty], mut fields: impl Iterator<Item = &'p Ident>) -> bool {
        let pos = name.pos;
        let id = TypeId { m: self.m, name: name.name.clone() };
        let t = Ty::Adt(id.clone(), self.adt_generics(&id).into_iter().map(Ty::Param).collect());
        // 构造性看声明，不看布局。例如 N[T] 必须先有 N[I64]，只有后者本身会装盒。
        let mut make = std::mem::take(&mut self.cx.sizes.borrow_mut().make);
        let ok = make.solve(self, &t);
        self.cx.sizes.borrow_mut().make = make;
        match ok {
            Some(true) => return false,
            None => self.report(diag("X0329", pos, format!("`{}` needs more than {MAX_INSTANCES} combinations of type arguments", name.name)).hint(SMALLER)),
            Some(false) => {
                let n = &name.name;
                let Some(i) = parts.iter().position(|part| self.required_cycle(&id, part)) else { return false };
                let field = fields.nth(i).map_or("next", |p| &p.name);
                let ty = &parts[i];
                self.report(diag("X0326", pos, format!("no value of `{n}` can ever be made: making one needs another `{n}` first"))
                    .hint(format!("make it optional, such as `{field}: Option[{ty}]`, or use a list")));
            }
        }
        true
    }

    /// 声明的记录、选择、区分类型，不看类型参数会是什么。`parts`：各个字段的类型。
    pub(super) fn fit_declared<'p>(&mut self, name: &Ident, parts: &[Ty], fields: impl Iterator<Item = &'p Ident>) {
        let id = TypeId { m: self.m, name: name.name.clone() };
        let t = Ty::Adt(id.clone(), self.adt_generics(&id).into_iter().map(Ty::Param).collect());
        if let Some(again) = self.unfolds(&t) {
            if again {
                self.report(
                    diag("X0329", name.pos, format!("`{}` uses itself with a longer type argument each time, so the types it needs never end", name.name))
                        .hint("when a type uses itself, give it the same type arguments as in its declaration, such as `record Node[T] { next: List[Node[T]] }`"),
                );
            } else {
                // 里面用到的类型自己就太长时，在声明它的地方报。
                let mut used = Vec::new();
                parts.iter().for_each(|p| p.walk(&mut |x| if let Ty::Adt(i, _) = x { used.push(i.clone()) }));
                let own = |me: &Self, i: &TypeId| Ty::Adt(i.clone(), me.adt_generics(i).into_iter().map(Ty::Param).collect());
                if !used.iter().any(|i| self.unfolds(&own(self, i)).is_some()) {
                    self.report(diag("X0329", name.pos, too_long(&format!("a type used in `{}`", name.name))).hint(NAMED));
                }
            }
            return;
        }
        let big = self.too_big(&t);
        if self.cx.sizes.borrow().rings.contains(&id) {
            self.report(diag("X0326", name.pos, format!("`{}` contains another `{}`, so a value would never end", name.name, name.name))
                .hint("make one of them a list, such as `List[T]`"));
        } else if !self.uninhabited(name, parts, fields) && big && !parts.iter().any(|p| self.too_big(p)) {
            let why = self.size(&t).why();
            self.report(diag("X0329", name.pos, format!("`{}` {why}", name.name)).hint(SMALLER));
        }
    }

    /// 泛型的记录、选择里用到的类型（`List`、`Map` 里面的也算）是不是会变得太长：`next: List[Node[List[T]]]`。
    /// 会的时候，返回里面是不是又用到它自己。
    pub(super) fn unfolds(&mut self, t: &Ty) -> Option<bool> {
        let mut seen: HashSet<Ty> = HashSet::new();
        let t0 = t;
        let mut todo = if matches!(t, Ty::Adt(_, args) if !args.is_empty()) { vec![t.clone()] } else { Vec::new() };
        while let Some(t) = todo.pop() {
            let Ty::Adt(id, args) = &t else { continue };
            let mut inside: Vec<Ty> = self.record_fields(id, args).unwrap_or_default().into_iter().map(|(_, x)| x).collect();
            inside.extend(self.variants(id, args).unwrap_or_default().into_iter().flat_map(|(_, fs)| fs.unwrap_or_default()).map(|(_, x)| x));
            for x in &inside {
                if self.span(x).too_long() {
                    let me = |x: &Ty| matches!((x, &t0), (Ty::Adt(a, _), Ty::Adt(b, _)) if a == b);
                    return Some(seen.iter().any(me));
                }
                // 总是接着看刚找到的：越来越长的几十步就超过上限。
                x.walk(&mut |x| {
                    if matches!(x, Ty::Adt(_, args) if !args.is_empty()) && !seen.contains(x) {
                        seen.insert(x.clone());
                        todo.push(x.clone());
                    }
                });
            }
        }
        None
    }

    /// 表达式的类型。太长的报一次，然后当作不知道，免得外面的表达式再翻倍。
    pub(super) fn fit(&mut self, t: Ty, e: &'w Expr) -> Ty {
        match &t {
            Ty::Adt(_, args) if args.is_empty() => return t,
            Ty::List(_) | Ty::Map(..) | Ty::Opt(_) | Ty::Res(..) | Ty::Union(_) | Ty::Preview(_) | Ty::Anon(_) | Ty::Adt(..) | Ty::Func(..) | Ty::Var(_) => {}
            _ => return t,
        }
        let span = self.span(&t);
        if span.too_long() {
            self.long_type(e.pos, NAMED);
            return Ty::Unknown;
        }
        if span.open {
            self.open.push((t.clone(), e.pos));
        }
        if !self.gens.is_empty() {
            self.typed.sites.push(Site { from: self.owner, at: key(e), pos: e.pos, call: false });
        }
        let z = self.zonk(&t);
        self.big_value(&z, e.pos);
        t
    }

    /// 整个文件看完：当时还没有推断出来的类型，现在可能太长了。
    pub(super) fn fit_open(&mut self) {
        for (t, pos) in std::mem::take(&mut self.open) {
            if self.span(&t).too_long() {
                self.long_type(pos, NAMED);
                // 不能再代入了：每代入一次都要把它整个写出来。
                self.inf.forget();
                return;
            }
        }
    }

    /// 算完一个常量以后，数把别的常量代进去以后有多少个式子。`self` 是算它用的那一份。
    pub(super) fn const_len(&self, node: Key) {
        let mut cs = self.cx.consts.borrow_mut();
        let mut used = 0u64;
        let mut inner = false;
        for r in self.typed.refs.values() {
            let other = match r {
                Ref::Const { file, item } => match self.cx.w.files[*file].ast.as_ref().map(|a| &a.items[*item].kind) {
                    Some(ItemKind::Const(d)) => key(d),
                    _ => continue,
                },
                Ref::Member(n) => match self.member(n) {
                    Some(Member::Const(d)) => key(d),
                    _ => continue,
                },
                _ => continue,
            };
            inner |= cs.long.contains_key(&other);
            used = used.saturating_add(cs.len.get(&other).copied().unwrap_or(1));
        }
        for other in &self.defaults {
            inner |= cs.long.contains_key(other);
            used = used.saturating_add(cs.len.get(other).copied().unwrap_or(1));
        }
        cs.len.insert(node, used.saturating_add(self.typed.types.len() as u64));
        if used > MAX_CONST {
            cs.long.insert(node, (!inner).then_some(used));
        }
    }

    pub(super) fn long_const(&mut self, node: Key, name: &Ident, default: bool) {
        let n = self.cx.consts.borrow().long.get(&node).copied();
        if let Some(Some(n)) = n {
            let text = if default {
                format!("the default of field `{}` is too long: with the constants and defaults it uses filled in, it has {n} expressions (at most {MAX_CONST})", name.name)
            } else {
                format!("constant `{}` is too long: with the constants it uses filled in, it has {n} expressions (at most {MAX_CONST})", name.name)
            };
            self.report(
                diag("X0329", name.pos, text)
                    .hint("a constant is computed where it is used, so constants built on constants double each time; write one of those in the middle as a finished value"),
            );
        }
    }
}

/// 泛型函数里的一处调用，或者一个值：类型要等知道泛型参数是什么才定得下来。
#[derive(Debug, Clone, Copy)]
pub struct Site {
    /// 写在哪个声明里：文件和第几项。
    pub from: (FileId, usize),
    /// 表达式的键。
    pub at: Key,
    pub pos: Pos,
    pub call: bool,
}

/// 一个泛型函数和它的泛型参数。
type Instance = ((FileId, usize), Vec<Ty>);

/// 从不是泛型的代码出发，把泛型函数按实际类型展开，看有没有太大的、展开不完的。
pub fn check_instances(cx: &Ctx, typed: &Typed) -> Vec<(FileId, Diag)> {
    let mut sites: HashMap<(FileId, usize), Vec<Site>> = HashMap::new();
    for s in &typed.sites {
        sites.entry(s.from).or_default().push(*s);
    }
    let mut fx = Fx::blank(cx, 0);
    let mut names: HashMap<(FileId, usize), Vec<String>> = HashMap::new();
    let mut generics = |fx: &mut Fx, (f, i): (FileId, usize)| {
        names
            .entry((f, i))
            .or_insert_with(|| {
                (fx.f, fx.m) = (f, cx.w.files[f].module);
                let sig = match cx.w.files[f].ast.as_ref().map(|a| &a.items[i].kind) {
                    Some(ItemKind::Fn(fd)) => fx.method_sig(f, fd),
                    Some(ItemKind::Act(a)) => fx.act_sig(f, &a.sig),
                    _ => Signature::default(),
                };
                sig.generics.into_iter().map(|(n, _)| n).collect()
            })
            .clone()
    };
    let mut out: Vec<(FileId, Diag)> = Vec::new();
    // 一行只报一次：调用和它的参数多半是同一件事。
    let mut said: HashSet<(FileId, u32)> = HashSet::new();
    let mut seen: HashSet<Instance> = HashSet::new();
    let mut count: HashMap<(FileId, usize), usize> = HashMap::new();
    // 最后一项：用户自己的代码里引起这次展开的调用。标准库里的问题报在那里。
    let mut todo: Vec<(Instance, Option<(FileId, Pos)>)> = Vec::new();
    let mut starts: Vec<(FileId, usize)> = sites.keys().copied().collect();
    starts.sort_unstable();
    for s in starts {
        if generics(&mut fx, s).is_empty() {
            todo.push(((s, Vec::new()), None));
        }
    }
    while let Some(((from, args), origin)) = todo.pop() {
        let map = Fx::gen_map(&generics(&mut fx, from), &args);
        let spans: HashMap<String, Span> = map.iter().map(|(n, t)| (n.clone(), fx.span(t))).collect();
        let std = cx.w.is_std(cx.w.files[from.0].module);
        for s in sites.get(&from).into_iter().flatten() {
            let here = if std { origin.unwrap_or((from.0, s.pos)) } else { (from.0, s.pos) };
            let mut say = |code: Diag| {
                if said.insert((here.0, here.1.line)) {
                    out.push((here.0, code));
                }
            };
            if !s.call {
                let Some(t) = typed.types.get(&s.at) else { continue };
                if fx.span_with(&spans, t).too_long() {
                    say(diag("X0329", here.1, too_long("with its type arguments filled in, this type")).hint(NAMED));
                    continue;
                }
                let t = t.subst(&map);
                if let Some(n) = fx.first_too_big(&t) {
                    say(diag("X0329", here.1, format!("with its type arguments filled in, {}{}", shown(&t), n.why())).hint(SMALLER));
                }
                continue;
            }
            let Some(Callee::Item { file, item, targs }) = typed.calls.get(&s.at) else { continue };
            let to = (*file, *item);
            let name = match cx.w.files[*file].ast.as_ref().map(|a| &a.items[*item].kind) {
                Some(ItemKind::Fn(fd)) => fd.sig.name.name.as_str(),
                Some(ItemKind::Act(a)) => a.sig.name.name.as_str(),
                _ => continue,
            };
            if targs.iter().any(|t| fx.span_with(&spans, t).too_long()) {
                say(diag("X0329", here.1, format!("with the type arguments filled in, those of `{name}` get longer at every level, with more than {MAX_TERMS} items or {MAX_DEPTH} levels"))
                    .hint("when each call wraps its argument once more, every level needs its own copy of the function; always use the same type, for example keep the levels in a `List`"));
                continue;
            }
            let next = (to, targs.iter().map(|t| t.subst(&map)).collect());
            if seen.contains(&next) {
                continue;
            }
            let n = count.entry(to).or_insert(0);
            *n += 1;
            if *n > MAX_INSTANCES {
                if *n == MAX_INSTANCES + 1 {
                    say(diag("X0329", here.1, format!("`{name}` is used with more than {MAX_INSTANCES} different types, which is too many")).hint("check whether every call uses a new type argument"));
                }
                continue;
            }
            seen.insert(next.clone());
            todo.push((next, Some(here)));
        }
    }
    out
}
