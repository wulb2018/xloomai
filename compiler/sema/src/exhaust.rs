//! `match` 是否处理了所有情况（spec/types.md 6.4）。
//!
//! 用模式矩阵的"有用性"算法：如果再加一个 `_` 分支还能匹配到某个值，就说明没处理完，
//! 同时构造出一个没被处理的例子，写进诊断。

use std::fmt;

use crate::ty::Ty;

/// 规整后的模式。
#[derive(Debug, Clone, PartialEq)]
pub enum Pat {
    /// `_`、新绑定，以及出过错的模式。
    Wild,
    /// 分支（选择的分支、`some` / `none`、`ok` / `err`、`true` / `false`）。
    Ctor(String, Vec<Pat>),
    /// 数字、字符串、字符字面量：只覆盖这一个值。
    Lit(String),
}

impl fmt::Display for Pat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Pat::Wild => write!(f, "_"),
            Pat::Lit(s) => write!(f, "{s}"),
            Pat::Ctor(n, args) => {
                write!(f, "{n}")?;
                if !args.is_empty() {
                    write!(f, "(")?;
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{a}")?;
                    }
                    write!(f, ")")?;
                }
                Ok(())
            }
        }
    }
}

/// 一个类型的全部分支：分支名和各个数据的类型。`None` 表示分支有无穷多个（数字、字符串等）。
pub type Ctors<'a> = dyn FnMut(&Ty) -> Option<Vec<(String, Vec<Ty>)>> + 'a;

/// 返回一个没被任何分支覆盖的例子；全部覆盖时返回 `None`。
pub fn missing(rows: &[Pat], ty: &Ty, ctors: &mut Ctors) -> Option<Pat> {
    let matrix: Vec<Vec<Pat>> = rows.iter().map(|p| vec![p.clone()]).collect();
    useful(&matrix, std::slice::from_ref(ty), ctors, 0).map(|mut w| w.remove(0))
}

fn useful(rows: &[Vec<Pat>], tys: &[Ty], ctors: &mut Ctors, depth: u32) -> Option<Vec<Pat>> {
    if tys.is_empty() {
        return if rows.is_empty() { Some(Vec::new()) } else { None };
    }
    // 递归的类型（例如树）不会无限展开：模式本身是有限的，到这个深度只剩通配。
    if depth > 32 {
        return None;
    }
    let ty = &tys[0];
    let rest = &tys[1..];
    let all = ctors(ty);
    let used: Vec<&str> = rows
        .iter()
        .filter_map(|r| match &r[0] {
            Pat::Ctor(n, _) => Some(n.as_str()),
            _ => None,
        })
        .collect();
    if let Some(all) = &all {
        let complete = !all.is_empty() && all.iter().all(|(n, _)| used.contains(&n.as_str()));
        if complete {
            for (n, args) in all {
                let spec = specialize(rows, n, args.len());
                let mut tys2 = args.clone();
                tys2.extend_from_slice(rest);
                if let Some(w) = useful(&spec, &tys2, ctors, depth + 1) {
                    let (a, b) = w.split_at(args.len());
                    let mut out = vec![Pat::Ctor(n.clone(), a.to_vec())];
                    out.extend_from_slice(b);
                    return Some(out);
                }
            }
            return None;
        }
    }
    let default: Vec<Vec<Pat>> = rows.iter().filter(|r| r[0] == Pat::Wild).map(|r| r[1..].to_vec()).collect();
    let w = useful(&default, rest, ctors, depth + 1)?;
    let head = match &all {
        Some(all) => match all.iter().find(|(n, _)| !used.contains(&n.as_str())) {
            Some((n, args)) => Pat::Ctor(n.clone(), vec![Pat::Wild; args.len()]),
            None => Pat::Wild,
        },
        None => Pat::Wild,
    };
    let mut out = vec![head];
    out.extend(w);
    Some(out)
}

fn specialize(rows: &[Vec<Pat>], name: &str, arity: usize) -> Vec<Vec<Pat>> {
    rows.iter()
        .filter_map(|r| {
            let mut v = match &r[0] {
                Pat::Ctor(n, args) if n == name => {
                    let mut a = args.clone();
                    a.resize(arity, Pat::Wild);
                    a
                }
                Pat::Wild => vec![Pat::Wild; arity],
                _ => return None,
            };
            v.extend_from_slice(&r[1..]);
            Some(v)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt_bool(t: &Ty) -> Option<Vec<(String, Vec<Ty>)>> {
        match t {
            Ty::Opt(x) => Some(vec![("some".into(), vec![(**x).clone()]), ("none".into(), vec![])]),
            Ty::Bool => Some(vec![("true".into(), vec![]), ("false".into(), vec![])]),
            _ => None,
        }
    }

    #[test]
    fn option_of_bool() {
        let ty = Ty::opt(Ty::Bool);
        let c = |n: &str, a: Vec<Pat>| Pat::Ctor(n.into(), a);
        let rows = vec![c("some", vec![c("true", vec![])]), c("none", vec![])];
        let w = missing(&rows, &ty, &mut opt_bool).expect("没处理 some(false)");
        assert_eq!(w.to_string(), "some(false)");
        let rows = vec![c("some", vec![Pat::Wild]), c("none", vec![])];
        assert!(missing(&rows, &ty, &mut opt_bool).is_none());
        assert!(missing(&[Pat::Wild], &Ty::Int(crate::ty::IntK::I64), &mut opt_bool).is_none());
        let w = missing(&[Pat::Lit("1".into())], &Ty::Int(crate::ty::IntK::I64), &mut opt_bool).expect("整数要兜底");
        assert_eq!(w.to_string(), "_");
    }
}
