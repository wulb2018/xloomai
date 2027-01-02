//! X 的类型 → XIR 的布局、规范文本和值的表示（spec/xir.md 第 3 节）。

use std::collections::HashMap;
use std::rc::Rc;

use x_sema::check::Query;
use x_sema::resolve::DefKind;
use x_sema::ty::{FloatK, IntK, Ty, TypeId};
use x_xir::xtype::{self, align_up, Layout};
use x_xir::MType;

/// 值在 SSA 里怎么放。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repr {
    /// 大小为 0：没有值。
    Zero,
    /// 一个机器值。
    Scalar(MType),
    /// 放在内存里，SSA 里是它的地址。
    Mem,
}

/// 记录或分支数据里的一个字段，`off` 从整个值的开头算起。
#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    off: u64,
    pub boxed: bool,
}

impl Field {
    pub fn offset(&self) -> u64 { self.off }

    /// 元数据之外只限直接布局的参数、映射项和固定的标准库结构。
    pub fn inline(&self) -> u64 {
        assert!(!self.boxed);
        self.off
    }
}

/// 值的结构（降级按它生成代码）。
#[derive(Debug, Clone)]
pub enum Shape {
    Zero,
    Bool,
    Int(IntK),
    Float(FloatK),
    Char,
    /// `Duration`、`Tokens`：`i64`。
    Qty,
    /// `String`、`Bytes`：`{ data: ptr @0, len: i64 @8 }`。
    Str,
    List(Ty),
    Map(Ty, Ty),
    Record(Vec<Field>),
    /// 带标签的值：`i32` 标签在偏移 0，各分支的数据从 `payload` 开始。
    Tagged { payload: u64, variants: Vec<(String, Vec<Field>)> },
}

#[derive(Debug, Clone)]
pub struct Info {
    pub lay: Layout,
    pub repr: Repr,
    pub shape: Shape,
}

impl Info {
    pub fn size(&self) -> u64 {
        self.lay.size
    }
    pub fn align(&self) -> u64 {
        self.lay.align
    }
}

fn int_mtype(k: IntK) -> MType {
    match k.bits() {
        8 => MType::I8,
        16 => MType::I16,
        32 => MType::I32,
        _ => MType::I64,
    }
}

/// 类型信息的查询与缓存。
pub struct Types<'c, 'w> {
    pub q: Query<'c, 'w>,
    cache: HashMap<String, Rc<Info>>,
}

impl<'c, 'w> Types<'c, 'w> {
    pub fn new(q: Query<'c, 'w>) -> Self {
        Types { q, cache: HashMap::new() }
    }

    /// 自己定义的类型的全名：模块全名 + `.` + 类型名。模块全名按 [`sym`] 转写（spec/xir.md 3.4），
    /// 单文件模块 `001-case` 写成 `001_2d_case`。
    pub fn full(&self, id: &TypeId) -> String {
        format!("{}.{}", sym(&self.q.world().modules[id.m].name), id.name)
    }

    /// 规范类型文本（3.4）。
    pub fn canon(&self, t: &Ty) -> String {
        match t {
            Ty::Unknown => "?".into(),
            Ty::Never => "Never".into(),
            Ty::Unit => "Unit".into(),
            Ty::Bool => "Bool".into(),
            Ty::Int(k) => k.name().into(),
            Ty::Float(k) => k.name().into(),
            Ty::Char => "Char".into(),
            Ty::Str => "String".into(),
            Ty::Bytes => "Bytes".into(),
            Ty::Duration => "Duration".into(),
            Ty::Tokens => "Tokens".into(),
            Ty::RangeErr => "RangeErr".into(),
            Ty::OverBudget => "OverBudget".into(),
            Ty::List(x) => format!("List[{}]", self.canon(x)),
            Ty::Map(k, v) => format!("Map[{}, {}]", self.canon(k), self.canon(v)),
            Ty::Opt(x) => format!("Option[{}]", self.canon(x)),
            Ty::Res(x, e) => format!("Result[{}, {}]", self.canon(x), self.canon(e)),
            Ty::Union(_) => self.union_members(t).iter().map(|m| self.canon(m)).collect::<Vec<_>>().join(" | "),
            Ty::Preview(x) => format!("Preview[{}]", self.canon(x)),
            Ty::Range(x) => format!("Range[{}]", self.canon(x)),
            Ty::Adt(id, args) => {
                if args.is_empty() {
                    self.full(id)
                } else {
                    format!("{}[{}]", self.full(id), args.iter().map(|a| self.canon(a)).collect::<Vec<_>>().join(", "))
                }
            }
            Ty::Handle(id) if id.name.is_empty() => "testing.Handle".into(),
            Ty::Iface(id) | Ty::Membrane(id) | Ty::Strand(id) | Ty::Handle(id) => self.full(id),
            Ty::Param(p) => format!("${p}"),
            Ty::Var(i) => format!("$var{i}"),
            Ty::Func(ps, r) => format!("fn({}) -> {}", ps.iter().map(|p| self.canon(p)).collect::<Vec<_>>().join(", "), self.canon(r)),
            Ty::Anon(fs) => format!("{{{}}}", fs.iter().map(|(n, x)| format!("{n}: {}", self.canon(x))).collect::<Vec<_>>().join(", ")),
        }
    }

    /// 错误并集的成员，按规范文本排序、去重（3.3）。
    pub fn union_members(&self, t: &Ty) -> Vec<Ty> {
        let mut ms: Vec<(String, Ty)> = t.members().into_iter().map(|m| (self.canon(&m), m)).collect();
        ms.sort_by(|a, b| a.0.cmp(&b.0));
        ms.dedup_by(|a, b| a.0 == b.0);
        ms.into_iter().map(|(_, m)| m).collect()
    }

    /// 结构文本（xir.md 6.3）：换线时比较新旧版本的 keep。类型的名字不算（记录、选择改名、换模块都不影响），
    /// 字段和分支的名字、顺序、类型算；区分类型按底层类型写。结构文本相同的两个类型布局一定相同。
    /// 不能交接的类型（lambda、依赖等）写成 `?`。
    pub fn shape(&mut self, t: &Ty) -> String {
        let mut stack = Vec::new();
        self.shape_in(t, &mut stack)
    }

    fn shape_in(&mut self, t: &Ty, stack: &mut Vec<String>) -> String {
        match t {
            Ty::Unit | Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Str | Ty::Bytes | Ty::Duration | Ty::Tokens | Ty::RangeErr | Ty::OverBudget => {
                self.canon(t)
            }
            Ty::List(x) => format!("List[{}]", self.shape_in(x, stack)),
            Ty::Map(k, v) => format!("Map[{}, {}]", self.shape_in(k, stack), self.shape_in(v, stack)),
            Ty::Opt(x) => format!("Option[{}]", self.shape_in(x, stack)),
            Ty::Res(x, e) => format!("Result[{}, {}]", self.shape_in(x, stack), self.shape_in(e, stack)),
            // 并集的标签按成员的规范文本排序（3.3），所以按这个顺序写出各成员的结构。
            Ty::Union(_) => {
                let ms = self.union_members(t);
                format!("({})", ms.iter().map(|m| self.shape_in(m, stack)).collect::<Vec<_>>().join(" | "))
            }
            Ty::Anon(fs) => {
                let fs = fs.clone();
                self.fields_shape(&fs, stack)
            }
            Ty::Adt(id, args) => {
                // 递归的类型：写成 `^n`，n 是往外数第几层。
                let key = self.canon(t);
                if let Some(i) = stack.iter().rposition(|k| *k == key) {
                    return format!("^{}", stack.len() - i);
                }
                stack.push(key);
                let out = match self.q.kind(id) {
                    Some(DefKind::Record) => {
                        let fs = self.q.record_fields(id, args);
                        self.fields_shape(&fs, stack)
                    }
                    Some(DefKind::Choice) => {
                        let vs = self.q.variants(id, args);
                        let mut parts = Vec::new();
                        for (n, fs) in vs {
                            match fs {
                                Some(fs) if !fs.is_empty() => parts.push(format!("{n} {}", self.fields_shape(&fs, stack))),
                                _ => parts.push(n),
                            }
                        }
                        format!("<{}>", parts.join(" | "))
                    }
                    Some(DefKind::Distinct) => {
                        let b = self.q.distinct_base(id);
                        self.shape_in(&b, stack)
                    }
                    _ => "?".into(),
                };
                stack.pop();
                out
            }
            _ => "?".into(),
        }
    }

    fn fields_shape(&mut self, fs: &[(String, Ty)], stack: &mut Vec<String>) -> String {
        format!("{{{}}}", fs.iter().map(|(n, x)| format!("{n}: {}", self.shape_in(x, stack))).collect::<Vec<_>>().join(", "))
    }

    /// 去掉区分类型和 `Preview` 的外壳：布局相同。
    pub fn strip(&mut self, t: &Ty) -> Ty {
        match t {
            Ty::Adt(id, _) if self.q.kind(id) == Some(DefKind::Distinct) => {
                let b = self.q.distinct_base(id);
                self.strip(&b)
            }
            Ty::Preview(x) => self.strip(x),
            other => other.clone(),
        }
    }

    pub fn info(&mut self, t: &Ty) -> Rc<Info> {
        let key = self.canon(t);
        if let Some(i) = self.cache.get(&key) {
            return i.clone();
        }
        let i = Rc::new(self.compute(t));
        self.cache.insert(key, i.clone());
        i
    }

    pub fn repr(&mut self, t: &Ty) -> Repr {
        self.info(t).repr
    }

    fn scalar(lay: Layout, mt: MType, shape: Shape) -> Info {
        Info { lay, repr: Repr::Scalar(mt), shape }
    }

    fn mem(lay: Layout, shape: Shape) -> Info {
        let repr = if lay.size == 0 { Repr::Zero } else { Repr::Mem };
        Info { lay, repr, shape }
    }

    fn fields_of(&mut self, fs: &[(String, Ty)], base: u64, parts: bool) -> (Vec<Field>, Layout) {
        let boxed: Vec<_> = fs.iter().map(|(_, t)| parts && self.q.boxed(t)).collect();
        let lays: Vec<_> = fs.iter().zip(&boxed).map(|((_, t), &b)| if b { Layout::new(8, 8) } else { self.info(t).lay }).collect();
        let (offs, lay) = xtype::record(&lays);
        let fields = fs.iter().zip(offs).zip(boxed).map(|(((n, t), o), boxed)| Field { boxed, name: n.clone(), ty: t.clone(), off: base + o }).collect();
        (fields, lay)
    }

    fn tagged(&mut self, vs: &[(String, Vec<(String, Ty)>)]) -> Info {
        let mut lays = Vec::new();
        for (_, fs) in vs {
            lays.push(self.fields_of(fs, 0, true).1);
        }
        let (p, lay) = xtype::tagged(&lays);
        let mut variants = Vec::new();
        for (n, fs) in vs {
            variants.push((n.clone(), self.fields_of(fs, p, true).0));
        }
        Info { lay, repr: Repr::Mem, shape: Shape::Tagged { payload: p, variants } }
    }

    fn compute(&mut self, t: &Ty) -> Info {
        let l = Layout::new;
        match t {
            Ty::Unit | Ty::Never | Ty::RangeErr | Ty::OverBudget | Ty::Unknown => Self::mem(l(0, 1), Shape::Zero),
            Ty::Bool => Self::scalar(l(1, 1), MType::I8, Shape::Bool),
            Ty::Int(k) => {
                let b = u64::from(k.bits() / 8);
                Self::scalar(l(b, b), int_mtype(*k), Shape::Int(*k))
            }
            // 句柄是宿主给的整数（xir.md 14.2）。
            Ty::Handle(_) => Self::scalar(l(8, 8), MType::I64, Shape::Int(IntK::I64)),
            Ty::Float(FloatK::F32) => Self::scalar(l(4, 4), MType::F32, Shape::Float(FloatK::F32)),
            Ty::Float(FloatK::F64) => Self::scalar(l(8, 8), MType::F64, Shape::Float(FloatK::F64)),
            Ty::Char => Self::scalar(l(4, 4), MType::I32, Shape::Char),
            Ty::Duration | Ty::Tokens => Self::scalar(l(8, 8), MType::I64, Shape::Qty),
            Ty::Str | Ty::Bytes => Self::mem(l(16, 8), Shape::Str),
            Ty::List(x) => Self::scalar(l(8, 8), MType::Ptr, Shape::List((**x).clone())),
            Ty::Map(k, v) => Self::scalar(l(8, 8), MType::Ptr, Shape::Map((**k).clone(), (**v).clone())),
            Ty::Opt(x) => self.tagged(&[("none".into(), vec![]), ("some".into(), vec![("value".into(), (**x).clone())])]),
            Ty::Res(x, e) => self.tagged(&[
                ("ok".into(), vec![("value".into(), (**x).clone())]),
                ("err".into(), vec![("error".into(), (**e).clone())]),
            ]),
            Ty::Union(_) => {
                let ms = self.union_members(t);
                let vs: Vec<(String, Vec<(String, Ty)>)> = ms.iter().map(|m| (self.canon(m), vec![("value".into(), m.clone())])).collect();
                self.tagged(&vs)
            }
            Ty::Preview(x) => (*self.info(x)).clone(),
            Ty::Anon(fs) => {
                let (fields, lay) = self.fields_of(fs, 0, false);
                Self::mem(lay, Shape::Record(fields))
            }
            Ty::Adt(id, args) => match self.q.kind(id) {
                Some(DefKind::Record) => {
                    let fs = self.q.record_fields(id, args);
                    let (fields, lay) = self.fields_of(&fs, 0, true);
                    Self::mem(lay, Shape::Record(fields))
                }
                Some(DefKind::Choice) => {
                    let vs: Vec<(String, Vec<(String, Ty)>)> =
                        self.q.variants(id, args).into_iter().map(|(n, fs)| (n, fs.unwrap_or_default())).collect();
                    self.tagged(&vs)
                }
                Some(DefKind::Distinct) => {
                    let b = self.q.distinct_base(id);
                    (*self.info(&b)).clone()
                }
                _ => Self::mem(l(0, 1), Shape::Zero),
            },
            // 依赖句柄、线本身、lambda、范围、没代入的泛型参数都不是能放进内存的值。
            Ty::Iface(_) | Ty::Membrane(_) | Ty::Strand(_) | Ty::Func(..) | Ty::Range(_) | Ty::Param(_) | Ty::Var(_) => {
                Self::mem(l(0, 1), Shape::Zero)
            }
        }
    }

    /// 类型里有没有堆上的部分（字符串、列表、映射）：复制时要深复制。
    pub fn has_heap(&mut self, t: &Ty) -> bool {
        let i = self.info(t);
        match &i.shape {
            Shape::Str | Shape::List(_) | Shape::Map(..) => true,
            Shape::Record(fs) => fs.iter().any(|f| f.boxed || self.has_heap(&f.ty)),
            Shape::Tagged { variants, .. } => variants.iter().any(|(_, fs)| fs.iter().any(|f| f.boxed || self.has_heap(&f.ty))),
            _ => false,
        }
    }

    /// 根或内联字段中含递归盒子。遇到容器就停，不沿着元素类型绕回来。
    pub fn has_box(&mut self, t: &Ty) -> bool {
        let i = self.info(t);
        match &i.shape {
            Shape::Record(fs) => fs.iter().any(|f| f.boxed || self.has_box(&f.ty)),
            Shape::Tagged { variants, .. } => variants.iter().any(|(_, fs)| fs.iter().any(|f| f.boxed || self.has_box(&f.ty))),
            _ => false,
        }
    }

    /// 类型里有没有可以就地修改的堆上部分（列表、映射）：放进可修改的位置时要复制，免得两个名字指向同一份数据。
    pub fn has_mut_heap(&mut self, t: &Ty) -> bool {
        let i = self.info(t);
        match &i.shape {
            Shape::List(_) | Shape::Map(..) => true,
            Shape::Record(fs) => fs.iter().any(|f| f.boxed || self.has_mut_heap(&f.ty)),
            Shape::Tagged { variants, .. } => variants.iter().any(|(_, fs)| fs.iter().any(|f| f.boxed || self.has_mut_heap(&f.ty))),
            _ => false,
        }
    }

    /// 选择、`Option`、`Result`、错误并集里第几个分支叫 `name`。
    pub fn variant_index(&mut self, t: &Ty, name: &str) -> Option<usize> {
        match &self.info(t).shape {
            Shape::Tagged { variants, .. } => variants.iter().position(|(n, _)| n == name),
            _ => None,
        }
    }
}

/// 模块、线的全名变成函数名的一部分（spec/xir.md 9.1、12.2）：字母、数字、`_`、`.` 不变，
/// 别的字符（例如单文件模块 `005-case` 里的 `-`）写成 `_` 加码点的十六进制再加 `_`。
pub fn sym(text: &str) -> String {
    let mut s = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            s.push(c);
        } else {
            s.push_str(&format!("_{:x}_", u32::from(c)));
        }
    }
    s
}

/// 把规范文本变成能放进符号名里的样子：只留字母、数字、`_`，再加上文本的散列，保证不同的类型得到不同的名字。
pub fn mangle(text: &str) -> String {
    let mut s: String = text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches('_').to_string();
    let mut h: u32 = 0x811c_9dc5;
    for b in text.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    if s.is_empty() {
        format!("t{h:08x}")
    } else {
        format!("{s}_{h:08x}")
    }
}

/// `x` 向上取整到 `a` 的倍数。
pub fn up(x: u64, a: u64) -> u64 {
    align_up(x, a)
}
