//! 预置类型上的内置方法（spec/types.md 附录 A）。

use crate::check::Signature as Sig;
use crate::ty::{IntK, Ty};

const I64: Ty = Ty::Int(IntK::I64);
const U8: Ty = Ty::Int(IntK::U8);

/// 内置方法自己的泛型参数名。用户写不出这个名字，不会和接收者里的泛型参数撞名。
pub const U: &str = "#U";

fn sig(name: &str, params: Vec<(&str, Ty)>, ret: Ty) -> Sig {
    Sig {
        label: format!("方法 `{name}`"),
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

/// 接收者类型（已解开变量）上名为 `name` 的内置方法。
pub fn method(recv: &Ty, name: &str) -> Option<Sig> {
    let s = match recv {
        Ty::List(t) => {
            let t = &**t;
            match name {
                "len" => sig(name, vec![], I64),
                "is_empty" => sig(name, vec![], Ty::Bool),
                "get" => sig(name, vec![("index", I64)], Ty::opt(t.clone())),
                "first" | "last" => sig(name, vec![], Ty::opt(t.clone())),
                "contains" => needs(sig(name, vec![("item", t.clone())], Ty::Bool), t, "Eq"),
                "map" => {
                    let mut s = sig(name, vec![("f", func(t, Ty::Param(U.into())))], Ty::list(Ty::Param(U.into())));
                    s.generics.push((U.into(), Vec::new()));
                    s
                }
                "filter" => sig(name, vec![("f", func(t, Ty::Bool))], Ty::list(t.clone())),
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
            _ => return None,
        },
        Ty::Res(t, _) => match name {
            "is_ok" | "is_err" => sig(name, vec![], Ty::Bool),
            "unwrap_or" => sig(name, vec![("default", (**t).clone())], (**t).clone()),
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
            "len", "is_empty", "get", "first", "last", "contains", "map", "filter", "any", "all", "reversed", "sorted", "push",
            "pop", "insert", "remove", "clear",
        ],
        Ty::Map(..) => &["len", "is_empty", "get", "contains", "keys", "values", "insert", "remove", "clear"],
        Ty::Str => &["len", "is_empty", "chars", "bytes", "split", "contains", "starts_with", "ends_with", "trim", "upper", "lower"],
        Ty::Bytes => &["len", "is_empty", "get", "slice", "find", "list"],
        Ty::Opt(_) => &["is_some", "is_none", "unwrap_or"],
        Ty::Res(..) => &["is_ok", "is_err", "unwrap_or"],
        _ => &[],
    }
}
