//! 预置类型上的内置方法（spec/types.md 附录 A）。

use crate::check::Signature as Sig;
use crate::load::ModId;
use crate::ty::{IntK, Ty, TypeId};

const I64: Ty = Ty::Int(IntK::I64);
const U8: Ty = Ty::Int(IntK::U8);

/// 内置方法自己的泛型参数名。用户写不出这个名字，不会和接收者里的泛型参数撞名。
pub const U: &str = "#U";

/// 能用 `+` 相加。只有内置方法有这个要求，用户写不出来。
pub const ADD: &str = "#Add";

fn sig(name: &str, params: Vec<(&str, Ty)>, ret: Ty) -> Sig {
    Sig {
        label: format!("method `{name}`"),
        params: params.into_iter().map(|(n, t)| (n.to_string(), t)).collect(),
        ret,
        ..Sig::default()
    }
}

fn mutating(mut s: Sig) -> Sig {
    s.recv_mut = true;
    s
}

fn needs(mut s: Sig, t: &Ty, bound: &'static str) -> Sig {
    s.req.push((t.clone(), bound));
    s
}

fn func(p: &Ty, r: Ty) -> Ty {
    Ty::Func(vec![p.clone()], Box::new(r))
}

/// 参数是 `|T| U` 的方法，`bound` 是对 `U` 的要求。
fn by(name: &str, t: &Ty, bound: Option<&str>, ret: impl FnOnce(Ty) -> Ty) -> Sig {
    let u = Ty::Param(U.into());
    let mut s = sig(name, vec![("f", func(t, u.clone()))], ret(u));
    s.generics.push((U.into(), bound.into_iter().map(String::from).collect()));
    s
}

/// 方法在 std/x/methods.x 里用 X 写时，是它的接收者类型的名字。
pub fn in_x(recv: &Ty, name: &str) -> Option<&'static str> {
    let (ty, names): (&str, &[&str]) = match recv {
        Ty::List(_) => ("List", &["slice", "chunks", "windows", "unique", "binary_search", "enumerate", "extend", "swap"]),
        Ty::Map(..) => ("Map", &["entries"]),
        Ty::Str => ("String", &["trim_start", "trim_end"]),
        Ty::Opt(_) => ("Option", &["ok_or"]),
        Ty::Res(..) => ("Result", &["ok", "err"]),
        _ => return None,
    };
    names.contains(&name).then_some(ty)
}

/// 接收者类型（已解开变量）上名为 `name` 的内置方法，不含用 X 写的（[`in_x`]）。
/// `collections` 是 std.collections 的编号：`partition` 的结果类型在那里。
pub fn method(recv: &Ty, name: &str, collections: Option<ModId>) -> Option<Sig> {
    let s = match recv {
        Ty::List(t) => {
            let t = &**t;
            match name {
                "len" => sig(name, vec![], I64),
                "is_empty" => sig(name, vec![], Ty::Bool),
                "get" => sig(name, vec![("index", I64)], Ty::opt(t.clone())),
                "first" | "last" => sig(name, vec![], Ty::opt(t.clone())),
                "contains" => needs(sig(name, vec![("item", t.clone())], Ty::Bool), t, "Eq"),
                "map" => by(name, t, None, Ty::list),
                "flat_map" => {
                    let mut s = by(name, t, None, Ty::list);
                    s.params[0].1 = func(t, s.ret.clone());
                    s
                }
                "sorted_by" => by(name, t, Some("Order"), |_| Ty::list(t.clone())),
                "min_by" | "max_by" => by(name, t, Some("Order"), |_| Ty::opt(t.clone())),
                "group_by" => by(name, t, Some("Hash"), |k| Ty::Map(Box::new(k), Box::new(Ty::list(t.clone())))),
                "fold" => {
                    let mut s = by(name, t, None, |u| u);
                    let u = s.ret.clone();
                    s.params = vec![("start".into(), u.clone()), ("f".into(), Ty::Func(vec![u.clone(), t.clone()], Box::new(u)))];
                    s
                }
                "find" => sig(name, vec![("f", func(t, Ty::Bool))], Ty::opt(t.clone())),
                "position" => sig(name, vec![("f", func(t, Ty::Bool))], Ty::opt(I64)),
                "count" => sig(name, vec![("f", func(t, Ty::Bool))], I64),
                "take" | "skip" => sig(name, vec![("n", I64)], Ty::list(t.clone())),
                "min" | "max" => needs(sig(name, vec![], Ty::opt(t.clone())), t, "Order"),
                "sum" => needs(sig(name, vec![], t.clone()), t, ADD),
                "filter" => sig(name, vec![("f", func(t, Ty::Bool))], Ty::list(t.clone())),
                "filter_map" => {
                    let mut s = by(name, t, None, Ty::list);
                    s.params[0].1 = func(t, Ty::opt(Ty::Param(U.into())));
                    s
                }
                "partition" => {
                    let ret = collections.map_or(Ty::Unknown, |m| Ty::Adt(TypeId { m, name: "Partition".into() }, vec![t.clone()]));
                    sig(name, vec![("f", func(t, Ty::Bool))], ret)
                }
                "sorted_with" => sig(name, vec![("before", Ty::Func(vec![t.clone(), t.clone()], Box::new(Ty::Bool)))], Ty::list(t.clone())),
                "any" | "all" => sig(name, vec![("f", func(t, Ty::Bool))], Ty::Bool),
                "reversed" => sig(name, vec![], Ty::list(t.clone())),
                "sorted" => needs(sig(name, vec![], Ty::list(t.clone())), t, "Order"),
                "push" => mutating(sig(name, vec![("item", t.clone())], Ty::Unit)),
                "pop" => mutating(sig(name, vec![], Ty::opt(t.clone()))),
                "insert" => mutating(sig(name, vec![("index", I64), ("item", t.clone())], Ty::Unit)),
                "remove" => mutating(sig(name, vec![("index", I64)], Ty::opt(t.clone()))),
                "clear" => mutating(sig(name, vec![], Ty::Unit)),
                _ => return None,
            }
        }
        Ty::Map(k, v) => {
            let (k, v) = (&**k, &**v);
            match name {
                "len" => sig(name, vec![], I64),
                "is_empty" => sig(name, vec![], Ty::Bool),
                "get" => sig(name, vec![("key", k.clone())], Ty::opt(v.clone())),
                "contains" => sig(name, vec![("key", k.clone())], Ty::Bool),
                "keys" => sig(name, vec![], Ty::list(k.clone())),
                "values" => sig(name, vec![], Ty::list(v.clone())),
                "map_values" => by(name, v, None, |u| Ty::Map(Box::new(k.clone()), Box::new(u))),
                "update" => mutating(sig(name, vec![("key", k.clone()), ("start", v.clone()), ("f", func(v, v.clone()))], Ty::Unit)),
                "insert" => mutating(sig(name, vec![("key", k.clone()), ("value", v.clone())], Ty::Unit)),
                "remove" => mutating(sig(name, vec![("key", k.clone())], Ty::opt(v.clone()))),
                "clear" => mutating(sig(name, vec![], Ty::Unit)),
                _ => return None,
            }
        }
        Ty::Str => match name {
            "len" => sig(name, vec![], I64),
            "is_empty" => sig(name, vec![], Ty::Bool),
            "chars" => sig(name, vec![], Ty::list(Ty::Char)),
            "bytes" => sig(name, vec![], Ty::Bytes),
            "split" => sig(name, vec![("sep", Ty::Str)], Ty::list(Ty::Str)),
            "contains" => sig(name, vec![("part", Ty::Str)], Ty::Bool),
            "starts_with" => sig(name, vec![("prefix", Ty::Str)], Ty::Bool),
            "ends_with" => sig(name, vec![("suffix", Ty::Str)], Ty::Bool),
            "trim" | "upper" | "lower" => sig(name, vec![], Ty::Str),
            _ => return None,
        },
        Ty::Bytes => match name {
            "len" => sig(name, vec![], I64),
            "is_empty" => sig(name, vec![], Ty::Bool),
            "get" => sig(name, vec![("index", I64)], Ty::opt(U8)),
            "slice" => sig(name, vec![("start", I64), ("end", I64)], Ty::Bytes),
            "find" => sig(name, vec![("part", Ty::Bytes)], Ty::opt(I64)),
            "list" => sig(name, vec![], Ty::list(U8)),
            _ => return None,
        },
        Ty::Opt(t) => match name {
            "is_some" | "is_none" => sig(name, vec![], Ty::Bool),
            "unwrap_or" => sig(name, vec![("default", (**t).clone())], (**t).clone()),
            "map" => by(name, t, None, Ty::opt),
            "and_then" => {
                let mut s = by(name, t, None, Ty::opt);
                s.params[0].1 = func(t, s.ret.clone());
                s
            }
            _ => return None,
        },
        Ty::Res(t, e) => match name {
            "is_ok" | "is_err" => sig(name, vec![], Ty::Bool),
            "unwrap_or" => sig(name, vec![("default", (**t).clone())], (**t).clone()),
            "map" => by(name, t, None, |u| Ty::Res(Box::new(u), e.clone())),
            "and_then" => {
                let mut s = by(name, t, None, |u| Ty::Res(Box::new(u), e.clone()));
                s.params[0].1 = func(t, s.ret.clone());
                s
            }
            "map_err" => by(name, e, None, |u| Ty::Res(t.clone(), Box::new(u))),
            _ => return None,
        },
        Ty::Int(k) => match name {
            "wrapping_add" | "wrapping_sub" | "wrapping_mul" => sig(name, vec![("other", recv.clone())], recv.clone()),
            "checked_add" | "checked_sub" | "checked_mul" => sig(name, vec![("other", recv.clone())], Ty::opt(recv.clone())),
            "pow" => sig(name, vec![("power", I64)], recv.clone()),
            "abs" if k.signed() => sig(name, vec![], recv.clone()),
            "count_ones" | "leading_zeros" | "trailing_zeros" => sig(name, vec![], I64),
            "rotate_left" | "rotate_right" => sig(name, vec![("bits", I64)], recv.clone()),
            _ => return None,
        },
        _ => return None,
    };
    Some(s)
}

/// 用于拼写建议：这个类型上全部内置方法的名字。
pub fn names(recv: &Ty) -> &'static [&'static str] {
    match recv {
        Ty::List(_) => &[
            "len", "is_empty", "get", "first", "last", "contains", "map", "flat_map", "filter", "any", "all", "find", "position", "count",
            "take", "skip", "reversed", "sorted", "sorted_by", "min", "max", "min_by", "max_by", "sum", "group_by", "fold", "push", "pop",
            "insert", "remove", "clear", "filter_map", "partition", "sorted_with", "slice", "chunks", "windows", "unique", "binary_search",
            "enumerate", "extend", "swap",
        ],
        Ty::Map(..) => &["len", "is_empty", "get", "contains", "keys", "values", "insert", "remove", "clear", "entries", "map_values", "update"],
        Ty::Str => &[
            "len", "is_empty", "chars", "bytes", "split", "contains", "starts_with", "ends_with", "trim", "trim_start", "trim_end", "upper", "lower",
        ],
        Ty::Bytes => &["len", "is_empty", "get", "slice", "find", "list"],
        Ty::Opt(_) => &["is_some", "is_none", "unwrap_or", "map", "and_then", "ok_or"],
        Ty::Res(..) => &["is_ok", "is_err", "unwrap_or", "map", "map_err", "and_then", "ok", "err"],
        Ty::Int(k) if k.signed() => &[
            "abs", "pow", "wrapping_add", "wrapping_sub", "wrapping_mul", "checked_add", "checked_sub", "checked_mul", "count_ones", "leading_zeros",
            "trailing_zeros", "rotate_left", "rotate_right",
        ],
        Ty::Int(_) => &[
            "pow", "wrapping_add", "wrapping_sub", "wrapping_mul", "checked_add", "checked_sub", "checked_mul", "count_ones", "leading_zeros",
            "trailing_zeros", "rotate_left", "rotate_right",
        ],
        _ => &[],
    }
}
