//! `x test` 自动检查 `act` 的撤销时要看哪些字段（testing.md 5.1）。
//!
//! 宿主报告字段的值，`x test` 比较。哪些字段比得出结果，只有编译器知道：除了 `act` 没有别处会改、
//! `backward` 又会改回去的，撤销以后才应该和原来一样。算的是“改到了哪里”，不看改成了什么。

use std::collections::{BTreeSet, HashMap, HashSet};

use x_syntax::ast::{Expr, ExprKind, ItemKind, MemberKind, Strand};

use crate::load::{FileId, World};
use crate::ty::Ty;
use crate::typed::{key, FnKey, Key, Typed};

/// 字段里的一处：`state.value` 是 `["state", "value"]`，`items[i].n` 是 `["items", "[]", "n"]`。
pub type Path = Vec<String>;

/// 一段代码改了哪些字段、调用了哪些函数。`back`：以后才执行的（`backward`、`undo`、补偿、`during`）。
#[derive(Debug, Default)]
pub struct Touched {
    pub writes: Vec<Write>,
    pub calls: Vec<(FnKey, bool)>,
}

#[derive(Debug)]
pub struct Write {
    pub path: Path,
    /// 改的是整个记录：看不出哪些字段是原样抄过去的。
    pub record: bool,
    pub back: bool,
}

/// 一根线的 `act` 撤销以后要比较的字段，写成 `state.value`、`items[].n`。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActFields {
    /// 要回到织入体执行完时的值。
    pub undo: Vec<String>,
    /// 换一种次序撤销，要留下一样的值。
    pub swap: Vec<String>,
}

/// `set` 的位置、方法的接收者说的是字段里的哪一处。
pub fn path_of(e: &Expr) -> Option<Path> {
    match &e.kind {
        ExprKind::Name(n) => Some(vec![n.clone()]),
        ExprKind::Field { base, name } if matches!(base.kind, ExprKind::SelfRef) => Some(vec![name.name.clone()]),
        ExprKind::Field { base, name } => {
            let mut p = path_of(base)?;
            p.push(name.name.clone());
            Some(p)
        }
        ExprKind::Index { base, .. } => {
            let mut p = path_of(base)?;
            p.push("[]".into());
            Some(p)
        }
        ExprKind::Paren(x) => path_of(x),
        _ => None,
    }
}

/// 是不是记录。类型推断不出时当作是，不查它。
pub fn is_record(w: &World, t: &Ty) -> bool {
    match t {
        Ty::Adt(id, _) => w.modules[id.m].files.iter().any(|&f| {
            let items = w.files[f].ast.iter().flat_map(|a| &a.items);
            items.into_iter().any(|it| matches!(&it.kind, ItemKind::Record(r) if r.name.name == id.name))
        }),
        Ty::Unknown => true,
        _ => false,
    }
}

struct Facts<'a> {
    touched: &'a HashMap<FnKey, Touched>,
}

impl Facts<'_> {
    /// 从这些函数出发，直接和间接改到的地方。
    fn reach<'s>(&'s self, from: impl IntoIterator<Item = FnKey>, out: &mut Vec<&'s Write>) {
        let mut todo: Vec<FnKey> = from.into_iter().collect();
        let mut seen = HashSet::new();
        while let Some(k) = todo.pop() {
            if let Some(t) = self.touched.get(&k).filter(|_| seen.insert(k)) {
                out.extend(&t.writes);
                todo.extend(t.calls.iter().map(|(c, _)| *c));
            }
        }
    }

    /// 一段代码里 `back` 是这个值的部分改到的地方。
    fn side<'s>(&'s self, t: &'s Touched, back: bool, out: &mut Vec<&'s Write>) {
        out.extend(t.writes.iter().filter(|w| w.back == back));
        self.reach(t.calls.iter().filter(|(_, b)| *b == back).map(|(k, _)| *k), out);
    }
}

fn starts(long: &[String], short: &[String]) -> bool {
    long.starts_with(short)
}

/// 每根有 `act` 的线要比较的字段，键是线的语法树节点。`touched` 里有这些文件里线的全部成员。
pub fn act_fields(w: &World, typed: &Typed, files: &[FileId], touched: &HashMap<FnKey, Touched>) -> HashMap<Key, ActFields> {
    let mut out = HashMap::new();
    for &f in files {
        let Some(ast) = &w.files[f].ast else { continue };
        for (i, it) in ast.items.iter().enumerate() {
            let ItemKind::Strand(s) = &it.kind else { continue };
            if s.members.iter().any(|m| matches!(m.kind, MemberKind::Act(_))) {
                out.insert(key(s), one(typed, s, |m| FnKey::Member { file: f, strand: i, member: m }, touched));
            }
        }
    }
    out
}

fn one(typed: &Typed, s: &Strand, at: impl Fn(usize) -> FnKey, touched: &HashMap<FnKey, Touched>) -> ActFields {
    let facts = Facts { touched };
    // `act` 往前改的、撤销时改的，别处改的。
    let (mut ahead, mut back, mut other) = (Vec::new(), Vec::new(), Vec::new());
    for (i, m) in s.members.iter().enumerate() {
        let k = at(i);
        let Some(t) = touched.get(&k) else { continue };
        match &m.kind {
            MemberKind::Act(_) => {
                facts.side(t, false, &mut ahead);
                facts.side(t, true, &mut back);
            }
            // 织入体开始时改的在记下原来的值以前。
            MemberKind::Weave(_) => facts.side(t, true, &mut other),
            MemberKind::Tool(_) | MemberKind::During(_) => facts.reach([k], &mut other),
            // 没有交给别的线的 `fn` 只会从上面这些地方调用到。
            MemberKind::Fn(_) if typed.served.contains(&key(m)) => facts.reach([k], &mut other),
            _ => {}
        }
    }
    let ours = |p: &Path| !other.iter().any(|o| starts(&o.path, p) || starts(p, &o.path));
    let undone = |w: &&&Write| {
        let p = &w.path;
        // `backward` 只管了其中一部分时，整个比较会把没管的也算进来。
        let part = ahead.iter().any(|a| a.path.len() > p.len() && starts(&a.path, p) && !back.iter().any(|b| b.path == a.path));
        !w.record && ours(p) && !part && ahead.iter().any(|a| starts(p, &a.path) || starts(&a.path, p))
    };
    let undo: BTreeSet<&Path> = back.iter().filter(undone).map(|w| &w.path).collect();
    let all: BTreeSet<&Path> = ahead.iter().chain(&back).map(|w| &w.path).filter(|p| ours(p)).collect();
    let swap = all.iter().filter(|p| !all.iter().any(|q| q.len() < p.len() && starts(p, q)));
    ActFields { undo: undo.into_iter().map(|p| text(p)).collect(), swap: swap.map(|p| text(p)).collect() }
}

fn text(p: &Path) -> String {
    p.join(".").replace(".[]", "[]")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::ActFields;

    /// 一根线的成员 → 要比较的字段。`act` 都叫 `go`。
    fn fields(body: &str) -> (String, String) {
        let src = format!(
            "/// 状态。\nrecord St {{\n    value: I64\n    hits: I64\n}}\n/// i\ninterface I @1 {{\n    act go(by: I64)\n    fn look() -> I64\n}}\n/// s\nstrand S @1 {{\n    /// i\n    give i: I@1\n    var st: St = St {{ value: 0, hits: 0 }}\n    var xs: List[St] = []\n    var n: I64 = 0\n    weave {{\n        provide i = self\n    }}\n{body}\n}}\n"
        );
        let path = crate::abs_path(&std::env::temp_dir().join("x-undo-test.x"));
        let prog = crate::load_program_overlay(&[path.to_str().expect("路径是 UTF-8")], HashMap::from([(path.clone(), src)])).expect("能装入");
        assert!(prog.report.diags.is_empty(), "{:?}", prog.report.diags.iter().map(|d| (&d.diag.message, d.diag.line)).collect::<Vec<_>>());
        let all: Vec<&ActFields> = prog.typed.act_fields.values().collect();
        assert_eq!(all.len(), 1);
        (all[0].undo.join(" "), all[0].swap.join(" "))
    }

    fn act(forward: &str, backward: &str) -> String {
        format!("    act go(by: I64) {{\n        forward {{\n            {forward}\n        }}\n        backward {{\n            {backward}\n        }}\n    }}\n")
    }

    const LOOK: &str = "    fn look() -> I64 {\n        return n\n    }";

    fn check(forward: &str, backward: &str, more: &str) -> (String, String) {
        fields(&format!("{}{}", act(forward, backward), if more.is_empty() { LOOK } else { more }))
    }

    fn is(got: (String, String), undo: &str, swap: &str) {
        assert_eq!((got.0.as_str(), got.1.as_str()), (undo, swap));
    }

    #[test]
    fn which_fields() {
        // 撤销时没有提到的 `hits` 不要求回到原样，但两种次序要一样。
        is(check("set st.value = st.value + by\n            set st.hits = st.hits + 1", "set st.value = st.value - by", ""), "st.value", "st.hits st.value");
        is(check("xs.push(St { value: by, hits: 0 })", "const last = xs.pop()\n            log(\"\\{last}\")", ""), "xs", "xs");
        is(check("set xs[0].value = by", "set xs[0].value = 0", ""), "xs[].value", "xs[].value");
        // 往前改的比撤销的多：整个比较会误报。
        is(check("set xs[0].hits = by\n            set xs[0].value = by", "set xs = copy([])", ""), "", "xs");
        // 整个记录换掉，看不出哪些是原样抄过去的。
        is(check("set st.value = by", "set st = St { value: 0, hits: st.hits }", ""), "", "st");
    }

    /// 别处也会改的不查：工具、交给别的线的 `fn`，隔着函数也算。
    #[test]
    fn changed_elsewhere() {
        let (f, b) = ("set n = n + by", "set n = n - by");
        is(check(f, b, ""), "n", "n");
        is(check(f, b, "    fn look() -> I64 {\n        set n = 1\n        return n\n    }"), "", "");
        is(check(f, b, &format!("{LOOK}\n    fn reset() {{\n        set n = 0\n    }}\n    /// t\n    tool t() {{\n        reset()\n    }}")), "", "");
        // 只有 `act` 自己用到的 `fn` 不算别处。
        is(check("shift(by)", "shift(0 - by)", &format!("{LOOK}\n    fn shift(by: I64) {{\n        set n = n + by\n    }}")), "n", "n");
    }
}
