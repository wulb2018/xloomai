//! 类型的表示、合一与显示（spec/types.md）。

use std::collections::HashMap;
use std::fmt;

use crate::load::ModId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntK {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

impl IntK {
    pub fn from_name(s: &str) -> Option<IntK> {
        Some(match s {
            "I8" => IntK::I8,
            "I16" => IntK::I16,
            "I32" => IntK::I32,
            "I64" => IntK::I64,
            "U8" => IntK::U8,
            "U16" => IntK::U16,
            "U32" => IntK::U32,
            "U64" => IntK::U64,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            IntK::I8 => "I8",
            IntK::I16 => "I16",
            IntK::I32 => "I32",
            IntK::I64 => "I64",
            IntK::U8 => "U8",
            IntK::U16 => "U16",
            IntK::U32 => "U32",
            IntK::U64 => "U64",
        }
    }

    pub fn signed(self) -> bool {
        matches!(self, IntK::I8 | IntK::I16 | IntK::I32 | IntK::I64)
    }

    pub fn bits(self) -> u32 {
        match self {
            IntK::I8 | IntK::U8 => 8,
            IntK::I16 | IntK::U16 => 16,
            IntK::I32 | IntK::U32 => 32,
            IntK::I64 | IntK::U64 => 64,
        }
    }

    pub fn range(self) -> (i128, i128) {
        let b = self.bits();
        if self.signed() {
            (-(1i128 << (b - 1)), (1i128 << (b - 1)) - 1)
        } else {
            (0, (1i128 << b) - 1)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatK {
    F32,
    F64,
}

impl FloatK {
    pub fn name(self) -> &'static str {
        match self {
            FloatK::F32 => "F32",
            FloatK::F64 => "F64",
        }
    }
}

/// 自己定义的类型：所在模块 + 名字。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeId {
    pub m: ModId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum Ty {
    /// 不知道的类型：标准库的结果、出过错的表达式。和任何类型都相容，不再报错。
    Unknown,
    /// 不会返回（`fail`、`return` 所在的分支）。
    Never,
    #[default]
    Unit,
    Bool,
    Int(IntK),
    Float(FloatK),
    Char,
    Str,
    Bytes,
    Duration,
    Tokens,
    RangeErr,
    OverBudget,
    List(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    Opt(Box<Ty>),
    /// `Result[T, E]`；`E` 可以是 `Union`。
    Res(Box<Ty>, Box<Ty>),
    /// 几个错误类型并列（至少两个，已排序、去重）。
    Union(Vec<Ty>),
    Preview(Box<Ty>),
    /// `a..b`：只出现在 `for` 里。
    Range(Box<Ty>),
    /// 记录、选择、区分类型。
    Adt(TypeId, Vec<Ty>),
    Iface(TypeId),
    Membrane(TypeId),
    Strand(TypeId),
    /// 测试里线的句柄（testing.md 3.2）。名字为空的是 `testing.Handle`：任何线的句柄。
    Handle(TypeId),
    /// 泛型参数（在声明它的函数或类型内部）。
    Param(String),
    /// 推断中的未知类型。
    Var(u32),
    /// lambda。
    Func(Vec<Ty>, Box<Ty>),
    /// `together { a: ..., b: ... }` 的结果。
    Anon(Vec<(String, Ty)>),
}

impl Ty {
    pub fn list(t: Ty) -> Ty {
        Ty::List(Box::new(t))
    }
    pub fn opt(t: Ty) -> Ty {
        Ty::Opt(Box::new(t))
    }
    pub fn res(t: Ty, e: Ty) -> Ty {
        Ty::Res(Box::new(t), Box::new(e))
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int(_) | Ty::Float(_))
    }

    pub fn has_var(&self) -> bool {
        let mut found = false;
        self.walk(&mut |t| {
            if matches!(t, Ty::Var(_)) {
                found = true;
            }
        });
        found
    }

    pub fn walk(&self, f: &mut impl FnMut(&Ty)) {
        f(self);
        match self {
            Ty::List(a) | Ty::Opt(a) | Ty::Preview(a) | Ty::Range(a) => a.walk(f),
            Ty::Map(a, b) | Ty::Res(a, b) => {
                a.walk(f);
                b.walk(f);
            }
            Ty::Union(xs) | Ty::Adt(_, xs) => xs.iter().for_each(|x| x.walk(f)),
            Ty::Func(ps, r) => {
                ps.iter().for_each(|x| x.walk(f));
                r.walk(f);
            }
            Ty::Anon(fs) => fs.iter().for_each(|(_, x)| x.walk(f)),
            _ => {}
        }
    }

    /// 自底向上替换每个子类型。
    pub fn map(&self, f: &impl Fn(&Ty) -> Option<Ty>) -> Ty {
        if let Some(t) = f(self) {
            return t;
        }
        let b = |t: &Ty| Box::new(t.map(f));
        match self {
            Ty::List(a) => Ty::List(b(a)),
            Ty::Opt(a) => Ty::Opt(b(a)),
            Ty::Preview(a) => Ty::Preview(b(a)),
            Ty::Range(a) => Ty::Range(b(a)),
            Ty::Map(x, y) => Ty::Map(b(x), b(y)),
            Ty::Res(x, y) => Ty::Res(b(x), b(y)),
            Ty::Union(xs) => union(xs.iter().map(|x| x.map(f)).collect()),
            Ty::Adt(id, xs) => Ty::Adt(id.clone(), xs.iter().map(|x| x.map(f)).collect()),
            Ty::Func(ps, r) => Ty::Func(ps.iter().map(|x| x.map(f)).collect(), b(r)),
            Ty::Anon(fs) => Ty::Anon(fs.iter().map(|(n, x)| (n.clone(), x.map(f))).collect()),
            t => t.clone(),
        }
    }

    /// 把泛型参数换成实际类型。
    pub fn subst(&self, m: &HashMap<String, Ty>) -> Ty {
        if m.is_empty() {
            return self.clone();
        }
        self.map(&|t| match t {
            Ty::Param(n) => m.get(n).cloned(),
            _ => None,
        })
    }

    /// `Result` 的错误部分拆成各个错误类型。
    pub fn members(&self) -> Vec<Ty> {
        match self {
            Ty::Union(xs) => xs.clone(),
            t => vec![t.clone()],
        }
    }
}

/// 没有数据的预置错误：`match` 里直接写名字，和选择的分支一样用（types.md 6.4）。
pub fn prelude_err(t: &Ty) -> Option<&'static str> {
    match t {
        Ty::OverBudget => Some("OverBudget"),
        Ty::RangeErr => Some("RangeErr"),
        _ => None,
    }
}

/// `n` 是预置错误的名字，不能拿来当新名字。
pub fn is_prelude_err(n: &str) -> bool {
    matches!(n, "OverBudget" | "RangeErr")
}

/// 把几个错误类型并成一个：展开嵌套、去重、排序；只有一个时就是它本身。
pub fn union(xs: Vec<Ty>) -> Ty {
    let mut out: Vec<Ty> = Vec::new();
    for x in xs {
        for m in x.members() {
            if !out.contains(&m) {
                out.push(m);
            }
        }
    }
    out.sort_by_key(|t| t.to_string());
    if out.len() == 1 {
        out.pop().expect("length checked just before")
    } else {
        Ty::Union(out)
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn args(f: &mut fmt::Formatter<'_>, xs: &[Ty]) -> fmt::Result {
            if xs.is_empty() {
                return Ok(());
            }
            write!(f, "[")?;
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{x}")?;
            }
            write!(f, "]")
        }
        match self {
            Ty::Unknown | Ty::Var(_) => write!(f, "?"),
            Ty::Never => write!(f, "(never returns)"),
            Ty::Unit => write!(f, "Unit"),
            Ty::Bool => write!(f, "Bool"),
            Ty::Int(k) => write!(f, "{}", k.name()),
            Ty::Float(k) => write!(f, "{}", k.name()),
            Ty::Char => write!(f, "Char"),
            Ty::Str => write!(f, "String"),
            Ty::Bytes => write!(f, "Bytes"),
            Ty::Duration => write!(f, "Duration"),
            Ty::Tokens => write!(f, "Tokens"),
            Ty::RangeErr => write!(f, "RangeErr"),
            Ty::OverBudget => write!(f, "OverBudget"),
            Ty::List(a) => write!(f, "List[{a}]"),
            Ty::Map(a, b) => write!(f, "Map[{a}, {b}]"),
            Ty::Opt(a) => write!(f, "Option[{a}]"),
            Ty::Res(a, b) => write!(f, "Result[{a}, {b}]"),
            Ty::Union(xs) => {
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        write!(f, " | ")?;
                    }
                    write!(f, "{x}")?;
                }
                Ok(())
            }
            Ty::Preview(a) => write!(f, "Preview[{a}]"),
            Ty::Range(a) => write!(f, "range of {a}"),
            Ty::Adt(id, xs) => {
                write!(f, "{}", id.name)?;
                args(f, xs)
            }
            Ty::Handle(id) if id.name.is_empty() => write!(f, "testing.Handle"),
            Ty::Iface(id) | Ty::Membrane(id) | Ty::Strand(id) | Ty::Handle(id) => write!(f, "{}", id.name),
            Ty::Param(n) => write!(f, "{n}"),
            Ty::Func(ps, r) => {
                write!(f, "|")?;
                for (i, x) in ps.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{x}")?;
                }
                write!(f, "| {r}")
            }
            Ty::Anon(fs) => {
                write!(f, "{{ ")?;
                for (i, (n, x)) in fs.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{n}: {x}")?;
                }
                write!(f, " }}")
            }
        }
    }
}

/// 推断用的变量表。
#[derive(Default, Clone)]
pub struct Infer {
    vars: Vec<Option<Ty>>,
}

impl Infer {
    pub fn fresh(&mut self) -> Ty {
        self.vars.push(None);
        Ty::Var((self.vars.len() - 1) as u32)
    }

    pub fn snapshot(&self) -> Vec<Option<Ty>> {
        self.vars.clone()
    }

    pub fn restore(&mut self, s: Vec<Option<Ty>>) {
        self.vars = s;
    }

    /// 变量 `i` 推断成了什么。
    pub fn bound(&self, i: u32) -> Option<&Ty> {
        self.vars[i as usize].as_ref()
    }

    /// 所有变量都当作不知道。
    pub fn forget(&mut self) {
        self.vars.iter_mut().for_each(|v| *v = Some(Ty::Unknown));
    }

    /// 只解开最外层的变量。
    pub fn shallow(&self, t: &Ty) -> Ty {
        let mut t = t.clone();
        while let Ty::Var(i) = t {
            match &self.vars[i as usize] {
                Some(x) => t = x.clone(),
                None => break,
            }
        }
        t
    }

    /// 把能解开的变量全部解开。
    pub fn zonk(&self, t: &Ty) -> Ty {
        t.map(&|x| match x {
            Ty::Var(i) => self.vars[*i as usize].as_ref().map(|y| self.zonk(y)),
            _ => None,
        })
    }

    fn occurs(&self, v: u32, t: &Ty) -> bool {
        let t = self.zonk(t);
        let mut found = false;
        t.walk(&mut |x| {
            if *x == Ty::Var(v) {
                found = true;
            }
        });
        found
    }

    /// 让两个类型相同。失败时可能已经绑定了一部分变量，调用方要自己用 snapshot 恢复。
    pub fn unify(&mut self, a: &Ty, b: &Ty) -> bool {
        let a = self.shallow(a);
        let b = self.shallow(b);
        match (&a, &b) {
            (Ty::Unknown, _) | (_, Ty::Unknown) | (Ty::Never, _) | (_, Ty::Never) => true,
            (Ty::Var(i), Ty::Var(j)) if i == j => true,
            (Ty::Var(i), t) | (t, Ty::Var(i)) => {
                if self.occurs(*i, t) {
                    return false;
                }
                self.vars[*i as usize] = Some(t.clone());
                true
            }
            (Ty::List(x), Ty::List(y))
            | (Ty::Opt(x), Ty::Opt(y))
            | (Ty::Preview(x), Ty::Preview(y))
            | (Ty::Range(x), Ty::Range(y)) => self.unify(x, y),
            (Ty::Map(x1, y1), Ty::Map(x2, y2)) | (Ty::Res(x1, y1), Ty::Res(x2, y2)) => {
                self.unify(x1, x2) && self.unify(y1, y2)
            }
            (Ty::Union(xs), Ty::Union(ys)) => {
                xs.len() == ys.len() && xs.iter().all(|x| ys.iter().any(|y| self.zonk(x) == self.zonk(y)))
            }
            (Ty::Adt(i1, xs), Ty::Adt(i2, ys)) => {
                i1 == i2 && xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| self.unify(x, y))
            }
            (Ty::Func(p1, r1), Ty::Func(p2, r2)) => {
                p1.len() == p2.len() && p1.iter().zip(p2).all(|(x, y)| self.unify(x, y)) && self.unify(r1, r2)
            }
            (Ty::Anon(f1), Ty::Anon(f2)) => {
                f1.len() == f2.len() && f1.iter().zip(f2).all(|((n1, x), (n2, y))| n1 == n2 && self.unify(x, y))
            }
            _ => a == b,
        }
    }

    /// 尝试合一，失败就恢复原状。
    pub fn try_unify(&mut self, a: &Ty, b: &Ty) -> bool {
        let s = self.snapshot();
        if self.unify(a, b) {
            true
        } else {
            self.restore(s);
            false
        }
    }

    /// 实际类型 `actual` 能不能用在期望 `expected` 的地方：相同，或者错误类型属于期望的并列错误类型。
    pub fn assign(&mut self, actual: &Ty, expected: &Ty) -> bool {
        if self.try_unify(actual, expected) {
            return true;
        }
        let a = self.zonk(actual);
        let e = self.zonk(expected);
        match (&a, &e) {
            // 任何线的句柄都能传给 `testing.Handle`（testing.md 第 4 节）。
            (Ty::Handle(_), Ty::Handle(w)) if w.name.is_empty() => true,
            (Ty::Union(xs), Ty::Union(ys)) => {
                let s = self.snapshot();
                if xs.iter().all(|x| ys.iter().any(|y| self.try_unify(x, y))) {
                    return true;
                }
                self.restore(s);
                false
            }
            (x, Ty::Union(ys)) => ys.iter().any(|y| self.try_unify(x, y)),
            (Ty::Res(t1, e1), Ty::Res(t2, e2)) => {
                let s = self.snapshot();
                if self.unify(t1, t2) && self.assign(e1, e2) {
                    return true;
                }
                self.restore(s);
                false
            }
            _ => false,
        }
    }
}
