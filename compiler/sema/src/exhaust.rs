//! `match` 是否处理了所有情况，有没有走不到的分支（spec/types.md 6.4）。
//!
//! 用模式矩阵的"有用性"算法：如果再加一个 `_` 分支还能匹配到某个值，就说明没处理完，
//! 同时构造出一个没被处理的例子，写进诊断。一个分支前面的分支已经接住它能匹配的全部值，它就走不到。

use std::fmt;

use crate::ty::Ty;

/// 规整后的模式。
#[derive(Debug, Clone, PartialEq)]
pub enum Pat {
    /// `_`、新绑定，以及出过错的模式。
    Wild,
    /// 分支（选择的分支、`some` / `none`、`ok` / `err`、`true` / `false`）。
    Ctor(String, Vec<Pat>),
    /// 字符串、小数字面量：只覆盖这一个值。
    Lit(String),
    /// 整数、字符的一段，两头都包括。单个字面量是两头相同的一段。
    Range(i128, i128, Unit),
    /// 记录：名字，各个字段的名字和模式，按声明的顺序，一个不少。
    Record(String, Vec<(String, Pat)>),
    /// 列表：开头几项、末尾几项，中间还能不能有别的。
    List(Vec<Pat>, Vec<Pat>, bool),
    /// 几个里任意一个。
    Or(Vec<Pat>),
}

/// 一段里的值怎么写出来。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unit {
    Int,
    Char,
}

impl Unit {
    fn show(self, v: i128) -> String {
        match self {
            Unit::Int => v.to_string(),
            Unit::Char => u32::try_from(v)
                .ok()
                .and_then(char::from_u32)
                .map_or_else(|| "_".into(), |c| format!("'{}'", c.escape_debug())),
        }
    }
}

impl fmt::Display for Pat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |ps: &[Pat]| ps.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ");
        match self {
            Pat::Wild => write!(f, "_"),
            Pat::Lit(s) => write!(f, "{s}"),
            Pat::Range(a, b, u) if a == b => write!(f, "{}", u.show(*a)),
            Pat::Range(a, b, u) => write!(f, "{}..={}", u.show(*a), u.show(*b)),
            Pat::Ctor(n, args) if args.is_empty() => write!(f, "{n}"),
            Pat::Ctor(n, args) => write!(f, "{n}({})", list(args)),
            Pat::Record(n, fields) => {
                let said: Vec<String> = fields.iter().filter(|(_, p)| *p != Pat::Wild).map(|(n, p)| format!("{n}: {p}")).collect();
                match (said.len(), fields.len()) {
                    (0, _) => write!(f, "_"),
                    (a, b) if a == b => write!(f, "{n} {{ {} }}", said.join(", ")),
                    _ => write!(f, "{n} {{ {}, .. }}", said.join(", ")),
                }
            }
            Pat::List(front, back, rest) => {
                let mut all: Vec<String> = front.iter().map(|p| p.to_string()).collect();
                if *rest {
                    all.push("..".into());
                }
                all.extend(back.iter().map(|p| p.to_string()));
                write!(f, "[{}]", all.join(", "))
            }
            Pat::Or(ps) => write!(f, "{}", ps.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(" | ")),
        }
    }
}

/// 一个类型的值可以怎么分。
pub enum Kinds {
    /// 有限的几个分支：分支名和各个数据的类型。
    Ctors(Vec<(String, Vec<Ty>)>),
    /// 整数、字符：能取的值，分成几段。
    Range(Vec<(i128, i128)>, Unit),
    /// 记录：名字、各个字段。
    Record(String, Vec<(String, Ty)>),
    /// 列表：每一项的类型。
    List(Ty),
    /// 分不完（字符串、小数等）。
    Open,
}

pub type KindsOf<'a> = dyn FnMut(&Ty) -> Kinds + 'a;

/// 一列里的一类值。
#[derive(Clone)]
enum Class {
    Ctor(String, usize),
    Lit(String),
    Range(i128, i128, Unit),
    Record(String, Vec<String>),
    /// 开头 `.0` 项、末尾 `.1` 项；`.2` 为真时中间还有别的。
    List(usize, usize, bool),
    /// 前面的模式一个也没有提到的值。带着一个写得出来的例子。
    Other(Pat),
}

/// 返回一个没被任何分支覆盖的例子；全部覆盖时返回 `None`。
pub fn missing(rows: &[Pat], ty: &Ty, kinds: &mut KindsOf) -> Option<Pat> {
    let matrix: Vec<Vec<Pat>> = rows.iter().map(|p| vec![p.clone()]).collect();
    useful(&matrix, &[Pat::Wild], std::slice::from_ref(ty), kinds).map(|mut w| w.remove(0))
}

/// `pat` 能匹配的值，是不是 `rows` 已经全接住了。
pub fn covered(rows: &[Pat], pat: &Pat, ty: &Ty, kinds: &mut KindsOf) -> bool {
    let matrix: Vec<Vec<Pat>> = rows.iter().map(|p| vec![p.clone()]).collect();
    useful(&matrix, std::slice::from_ref(pat), std::slice::from_ref(ty), kinds).is_none()
}

/// `row` 能匹配、`rows` 里哪一行都匹配不了的一个例子。
fn useful(rows: &[Vec<Pat>], row: &[Pat], tys: &[Ty], kinds: &mut KindsOf) -> Option<Vec<Pat>> {
    if tys.is_empty() {
        return if rows.is_empty() { Some(Vec::new()) } else { None };
    }
    if let Pat::Or(ps) = &row[0] {
        return ps.iter().find_map(|p| {
            let mut one = vec![p.clone()];
            one.extend_from_slice(&row[1..]);
            useful(rows, &one, tys, kinds)
        });
    }
    let rows: Vec<Vec<Pat>> = rows.iter().flat_map(|r| split_or(r)).collect();
    // 这一列谁都不挑：不用分开看。模式是有限的，所以一直往里展开也会停下来。
    if row[0] == Pat::Wild && rows.iter().all(|r| r[0] == Pat::Wild) {
        let rest: Vec<Vec<Pat>> = rows.iter().map(|r| r[1..].to_vec()).collect();
        let mut w = useful(&rest, &row[1..], &tys[1..], kinds)?;
        w.insert(0, Pat::Wild);
        return Some(w);
    }
    let heads: Vec<&Pat> = rows.iter().map(|r| &r[0]).chain([&row[0]]).filter(|p| **p != Pat::Wild).collect();
    let (classes, subs) = classes(&heads, kinds(&tys[0]));
    for (class, args) in classes.iter().zip(subs) {
        let Some(mine) = take(row, class) else { continue };
        let spec: Vec<Vec<Pat>> = rows.iter().filter_map(|r| take(r, class)).collect();
        let n = args.len();
        let mut tys2 = args;
        tys2.extend_from_slice(&tys[1..]);
        if let Some(mut w) = useful(&spec, &mine, &tys2, kinds) {
            let rest = w.split_off(n);
            let mut out = vec![build(class, w)];
            out.extend(rest);
            return Some(out);
        }
        if matches!(class, Class::Other(_)) {
            // 没提到的值也接住了：接得住它们的那些 `_`，别的类也接得住。
            return None;
        }
    }
    None
}

fn split_or(r: &[Pat]) -> Vec<Vec<Pat>> {
    let Pat::Or(ps) = &r[0] else { return vec![r.to_vec()] };
    ps.iter()
        .flat_map(|p| {
            let mut one = vec![p.clone()];
            one.extend_from_slice(&r[1..]);
            split_or(&one)
        })
        .collect()
}

/// 把一个类型的值分成几类，每一类里的值，这一列的模式要么都接得住，要么都接不住。还有各类里面的值的类型。
///
/// 有没提到的值时只看这一类：接得住它们的只有 `_`，`_` 也接得住别的类，所以别的类不会更差。
fn classes(heads: &[&Pat], kinds: Kinds) -> (Vec<Class>, Vec<Vec<Ty>>) {
    let other = |p: Pat| (vec![Class::Other(p)], vec![Vec::new()]);
    match kinds {
        Kinds::Ctors(all) => {
            let used = |n: &str| heads.iter().any(|h| matches!(h, Pat::Ctor(m, _) if m == n));
            // 要看的那一行挑了一个分支时，它自己那一类也要留着，所以全部列出来。
            let (mut cs, mut tys) = (Vec::new(), Vec::new());
            if let Some((n, args)) = all.iter().find(|(n, _)| !used(n)) {
                cs.push(Class::Other(Pat::Ctor(n.clone(), vec![Pat::Wild; args.len()])));
                tys.push(Vec::new());
            }
            for (n, args) in all.into_iter().filter(|(n, _)| used(n)) {
                cs.push(Class::Ctor(n, args.len()));
                tys.push(args);
            }
            (cs, tys)
        }
        Kinds::Range(domain, unit) => {
            // 在每一段的两头切开。
            let mut cuts: Vec<i128> = Vec::new();
            for (a, b) in &domain {
                cuts.extend([*a, *b + 1]);
            }
            for h in heads {
                if let Pat::Range(a, b, _) = h {
                    cuts.extend([*a, *b + 1]);
                }
            }
            cuts.sort_unstable();
            cuts.dedup();
            let named = heads.iter().any(|h| matches!(h, Pat::Range(a, b, _) if a != b));
            let (mut gap, mut cs) = (None, Vec::new());
            for w in cuts.windows(2) {
                let (a, b) = (w[0], w[1] - 1);
                if !domain.iter().any(|(x, y)| a >= *x && b <= *y) {
                    continue;
                }
                if heads.iter().any(|h| matches!(h, Pat::Range(x, y, _) if *x <= a && b <= *y)) {
                    cs.push(Class::Range(a, b, unit));
                } else if gap.is_none() {
                    // 只写了单个的值时，没处理的通常是“其余的”，说 `_` 更清楚。
                    gap = Some(Class::Other(if named { Pat::Range(a, b, unit) } else { Pat::Wild }));
                }
            }
            cs.splice(0..0, gap);
            let n = cs.len();
            (cs, vec![Vec::new(); n])
        }
        Kinds::Record(name, fields) => {
            let (names, tys) = fields.into_iter().unzip();
            (vec![Class::Record(name, names)], vec![tys])
        }
        Kinds::List(item) => {
            let (mut front, mut back, mut most, mut open) = (0, 0, 0, false);
            for h in heads {
                if let Pat::List(a, b, rest) = h {
                    if *rest {
                        front = front.max(a.len());
                        back = back.max(b.len());
                        open = true;
                    } else {
                        most = most.max(a.len() + 1);
                    }
                }
            }
            // 短的列表一个长度一类，再长的合成一类：那里只有带 `..` 的接得住。
            let short = most.max(if open { front + back } else { 0 });
            let mut cs: Vec<Class> = (0..short).map(|n| Class::List(n, 0, false)).collect();
            cs.push(Class::List(short - back, back, true));
            let tys = cs.iter().map(|c| if let Class::List(a, b, _) = c { vec![item.clone(); a + b] } else { Vec::new() }).collect();
            (cs, tys)
        }
        Kinds::Open => {
            let mut lits: Vec<String> = heads.iter().filter_map(|h| if let Pat::Lit(s) = h { Some(s.clone()) } else { None }).collect();
            lits.sort();
            lits.dedup();
            let (mut cs, mut tys) = other(Pat::Wild);
            tys.resize(lits.len() + 1, Vec::new());
            cs.extend(lits.into_iter().map(Class::Lit));
            (cs, tys)
        }
    }
}

/// 这一行接不接得住这一类；接得住时，把第一列换成里面的各个模式。
fn take(row: &[Pat], class: &Class) -> Option<Vec<Pat>> {
    let wild = |n: usize| vec![Pat::Wild; n];
    let mut out = match (&row[0], class) {
        (Pat::Wild, Class::Ctor(_, n)) => wild(*n),
        (Pat::Wild, Class::Record(_, fs)) => wild(fs.len()),
        (Pat::Wild, Class::List(a, b, _)) => wild(a + b),
        (Pat::Wild, _) => Vec::new(),
        (Pat::Ctor(n, args), Class::Ctor(m, k)) if n == m => {
            let mut a = args.clone();
            a.resize(*k, Pat::Wild);
            a
        }
        (Pat::Lit(a), Class::Lit(b)) if a == b => Vec::new(),
        (Pat::Range(x, y, _), Class::Range(a, b, _)) if x <= a && b <= y => Vec::new(),
        (Pat::Record(_, fs), Class::Record(_, names)) => names.iter().map(|n| fs.iter().find(|(m, _)| m == n).map_or(Pat::Wild, |f| f.1.clone())).collect(),
        (Pat::List(front, _, false), Class::List(n, 0, false)) if front.len() == *n => front.clone(),
        (Pat::List(front, back, true), Class::List(n, 0, false)) if front.len() + back.len() <= *n => {
            let mut a = front.clone();
            a.extend(wild(n - front.len() - back.len()));
            a.extend_from_slice(back);
            a
        }
        (Pat::List(front, back, true), Class::List(a, b, true)) => {
            let mut all = front.clone();
            all.extend(wild(a + b - front.len() - back.len()));
            all.extend_from_slice(back);
            all
        }
        _ => return None,
    };
    out.extend_from_slice(&row[1..]);
    Some(out)
}

fn build(class: &Class, mut args: Vec<Pat>) -> Pat {
    match class {
        Class::Ctor(n, _) => Pat::Ctor(n.clone(), args),
        Class::Lit(s) => Pat::Lit(s.clone()),
        Class::Range(a, b, u) => Pat::Range(*a, *b, *u),
        Class::Record(n, names) => Pat::Record(n.clone(), names.iter().cloned().zip(args).collect()),
        Class::List(a, _, rest) => {
            let back = args.split_off(*a);
            Pat::List(args, back, *rest)
        }
        Class::Other(p) => p.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ty::IntK;

    fn kinds(t: &Ty) -> Kinds {
        match t {
            Ty::Opt(x) => Kinds::Ctors(vec![("some".into(), vec![(**x).clone()]), ("none".into(), vec![])]),
            Ty::Bool => Kinds::Ctors(vec![("true".into(), vec![]), ("false".into(), vec![])]),
            Ty::Int(k) => Kinds::Range(vec![k.range()], Unit::Int),
            Ty::Char => Kinds::Range(vec![(0, 0xd7ff), (0xe000, 0x10ffff)], Unit::Char),
            Ty::List(x) => Kinds::List((**x).clone()),
            Ty::Unit => Kinds::Record("P".into(), vec![("x".into(), Ty::Bool), ("y".into(), Ty::Int(IntK::U8))]),
            _ => Kinds::Open,
        }
    }

    fn c(n: &str, a: Vec<Pat>) -> Pat {
        Pat::Ctor(n.into(), a)
    }

    fn r(a: i128, b: i128) -> Pat {
        Pat::Range(a, b, Unit::Int)
    }

    fn gap(rows: &[Pat], ty: &Ty) -> String {
        missing(rows, ty, &mut kinds).map_or_else(String::new, |w| w.to_string())
    }

    #[test]
    fn option_of_bool() {
        let ty = Ty::opt(Ty::Bool);
        assert_eq!(gap(&[c("some", vec![c("true", vec![])]), c("none", vec![])], &ty), "some(false)");
        assert_eq!(gap(&[c("some", vec![Pat::Wild]), c("none", vec![])], &ty), "");
        assert_eq!(gap(&[c("some", vec![Pat::Or(vec![c("true", vec![]), c("false", vec![])])])], &ty), "none");
    }

    #[test]
    fn integers_and_chars() {
        let (i, u) = (Ty::Int(IntK::I64), Ty::Int(IntK::U8));
        assert_eq!(gap(&[Pat::Wild], &i), "");
        assert_eq!(gap(&[r(1, 1)], &i), "_");
        assert_eq!(gap(&[r(0, 127), r(128, 255)], &u), "");
        assert_eq!(gap(&[r(0, 99), r(101, 255)], &u), "100");
        assert_eq!(gap(&[r(0, 99), r(150, 255)], &u), "100..=149");
        let a = |x: char, y: char| Pat::Range(x as i128, y as i128, Unit::Char);
        assert_eq!(gap(&[a('\0', '`'), a('{', '\u{10ffff}')], &Ty::Char), "'a'..='z'");
        assert_eq!(gap(&[a('\0', '\u{d7ff}'), a('\u{e000}', '\u{10ffff}')], &Ty::Char), "");
        assert!(covered(&[r(0, 9)], &r(3, 4), &i, &mut kinds));
        assert!(!covered(&[r(0, 9)], &r(3, 10), &i, &mut kinds));
        assert!(covered(&[r(0, 3), r(4, 9)], &r(2, 7), &i, &mut kinds));
    }

    #[test]
    fn records_and_lists() {
        let p = |x: Pat, y: Pat| Pat::Record("P".into(), vec![("x".into(), x), ("y".into(), y)]);
        let t = || c("true", vec![]);
        assert_eq!(gap(&[p(t(), Pat::Wild)], &Ty::Unit), "P { x: false, .. }");
        assert_eq!(gap(&[p(t(), Pat::Wild), p(Pat::Wild, r(0, 200))], &Ty::Unit), "P { x: false, y: 201..=255 }");
        assert_eq!(gap(&[p(Pat::Wild, Pat::Wild)], &Ty::Unit), "");
        let list = Ty::List(Box::new(Ty::Bool));
        let l = |f: Vec<Pat>, b: Vec<Pat>, rest| Pat::List(f, b, rest);
        let w = || Pat::Wild;
        assert_eq!(gap(&[l(vec![], vec![], false)], &list), "[_, ..]");
        assert_eq!(gap(&[l(vec![], vec![], false), l(vec![w()], vec![], true)], &list), "");
        assert_eq!(gap(&[l(vec![], vec![], false), l(vec![w(), w()], vec![], true)], &list), "[_]");
        assert_eq!(gap(&[l(vec![], vec![], false), l(vec![t()], vec![], true), l(vec![], vec![t()], true)], &list), "[false]");
        assert!(covered(&[l(vec![w()], vec![], true)], &l(vec![w(), w()], vec![], false), &list, &mut kinds));
        assert!(!covered(&[l(vec![w()], vec![], true)], &l(vec![], vec![], false), &list, &mut kinds));
    }

    #[test]
    fn strings() {
        let s = |x: &str| Pat::Lit(format!("\"{x}\""));
        assert_eq!(gap(&[s("a")], &Ty::Str), "_");
        assert!(covered(&[s("a"), s("b")], &s("a"), &Ty::Str, &mut kinds));
        assert!(!covered(&[s("a")], &s("b"), &Ty::Str, &mut kinds));
        assert!(covered(&[Pat::Wild], &s("b"), &Ty::Str, &mut kinds));
    }
}
