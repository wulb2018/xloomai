//! `act` 撤销以后，线的字段对不对（testing.md 5.1）。字段的值由测试宿主报告（xir.md 14.5），
//! 比较哪些由编译器给出（`x_sema::undo`）。

use std::collections::BTreeMap;

use x_sema::undo::ActFields;

use crate::json::Json;

/// 每根线（单元名）要比较的字段。
pub type Acts = BTreeMap<String, ActFields>;

/// 失败时显示的值最长多少个字。
const MAX_SHOWN: usize = 200;

/// 测试宿主报告的一根线：名字、原来的字段、撤销以后的字段。
fn strands(report: &Json) -> impl Iterator<Item = (&str, &Json, &Json)> {
    let all = report.get("acts").map(Json::arr).unwrap_or_default();
    all.iter().filter_map(|a| Some((a.get("strand")?.str()?, a.get("start")?, a.get("end")?)))
}

/// 撤销检查：没有回到原样的字段。
pub fn not_undone(acts: &Acts, report: &Json) -> Option<String> {
    let mut out = Vec::new();
    for (name, start, end) in strands(report) {
        for p in acts.get(name).iter().flat_map(|a| &a.undo) {
            if let Some((a, b)) = differ(p, start, end) {
                out.push(format!("{p} of {name} was {a}, and is {b} after the undo"));
            }
        }
    }
    (!out.is_empty()).then(|| out.join("; "))
}

/// 交换检查：两种次序留下的值不一样的字段。
pub fn order_matters(acts: &Acts, last_first: &Json, first_first: &Json) -> Option<String> {
    let mut out = Vec::new();
    for ((name, _, one), (other, _, two)) in strands(last_first).zip(strands(first_first)) {
        for p in acts.get(name).filter(|_| name == other).iter().flat_map(|a| &a.swap) {
            if let Some((a, b)) = differ(p, one, two) {
                out.push(format!("{p} of {name}: undoing the last act first leaves {a}, undoing the first act first leaves {b}"));
            }
        }
    }
    (!out.is_empty()).then(|| out.join("; "))
}

/// 两份字段里同一处的值不一样时，返回两边的写法。有一边没有这个值（不能写成 JSON）时不比。
fn differ(path: &str, a: &Json, b: &Json) -> Option<(String, String)> {
    let steps: Vec<&str> = path.split('.').flat_map(|s| s.split_inclusive("[]")).flat_map(split_index).collect();
    let (a, b) = (pick(a, &steps)?, pick(b, &steps)?);
    (!same(&a, &b)).then(|| (shown(&a), shown(&b)))
}

/// `items[]` → `items`、`[]`。
fn split_index(s: &str) -> Vec<&str> {
    match s.strip_suffix("[]") {
        Some("") => vec!["[]"],
        Some(name) => vec![name, "[]"],
        None => vec![s],
    }
}

/// 取出一处的值。`[]` 是每一项里的那一处。
fn pick(v: &Json, steps: &[&str]) -> Option<Json> {
    let Some((first, rest)) = steps.split_first() else { return Some(v.clone()) };
    match (v, *first) {
        (Json::Arr(xs), "[]") => xs.iter().map(|x| pick(x, rest)).collect::<Option<_>>().map(Json::Arr),
        (Json::Obj(fs), "[]") => fs.iter().map(|(k, x)| Some((k.clone(), pick(x, rest)?))).collect::<Option<_>>().map(Json::Obj),
        (Json::Obj(_), name) => pick(v.get(name)?, rest),
        _ => None,
    }
}

fn shown(v: &Json) -> String {
    let s = v.dump();
    match s.char_indices().nth(MAX_SHOWN) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

/// 小数差一点点、`Map` 的先后不同，都算一样。
fn same(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Num(x), Json::Num(y)) => x == y || close(x, y),
        (Json::Arr(xs), Json::Arr(ys)) => {
            let in_order = || xs.iter().zip(ys).all(|(x, y)| same(x, y));
            xs.len() == ys.len() && (in_order() || pairs(xs) && pairs(ys) && xs.iter().all(|x| ys.iter().any(|y| same(x, y))))
        }
        (Json::Obj(xs), Json::Obj(ys)) => xs.len() == ys.len() && xs.iter().all(|(k, x)| b.get(k).is_some_and(|y| same(x, y))),
        _ => a == b,
    }
}

/// 键不是文字的 `Map` 写成 `[键, 值]` 的数组（agent.md 第 2 节）。
fn pairs(xs: &[Json]) -> bool {
    xs.iter().all(|x| x.arr().len() == 2)
}

/// 两个整数要完全相同；有一个是小数时，差不到十亿分之一算一样。
fn close(x: &str, y: &str) -> bool {
    let whole = |s: &str| !s.contains(['.', 'e', 'E']);
    let (Ok(a), Ok(b)) = (x.parse::<f64>(), y.parse::<f64>()) else { return false };
    !(whole(x) && whole(y)) && (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn acts(undo: &[&str], swap: &[&str]) -> Acts {
        let own = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect();
        Acts::from([("m.S".to_string(), ActFields { undo: own(undo), swap: own(swap) })])
    }

    fn report(start: &str, end: &str) -> Json {
        parse(&format!(r#"{{"status": "pass", "acts": [{{"strand": "m.S", "start": {start}, "end": {end}}}]}}"#)).expect("是 JSON")
    }

    #[test]
    fn undone_fields_are_compared() {
        let r = report(r#"{"st": {"value": 0, "hits": 0}}"#, r#"{"st": {"value": 3, "hits": 2}}"#);
        assert_eq!(not_undone(&acts(&["st.value"], &[]), &r).unwrap(), "st.value of m.S was 0, and is 3 after the undo");
        assert_eq!(not_undone(&acts(&[], &["st.value"]), &r), None);
        // 宿主没有写的字段（不能写成 JSON）、没有要比较的线都跳过。
        assert_eq!(not_undone(&acts(&["other"], &[]), &r), None);
        assert_eq!(not_undone(&Acts::new(), &r), None);
        assert_eq!(not_undone(&acts(&["st"], &[]), &parse(r#"{"status": "pass"}"#).unwrap()), None);
    }

    #[test]
    fn items_and_order() {
        let r = |end: &str| report("{}", &format!(r#"{{"xs": {end}}}"#));
        let a = acts(&[], &["xs[].n"]);
        let (one, two) = (r(r#"[{"n": 1, "k": 5}, {"n": 2, "k": 6}]"#), r(r#"[{"n": 1, "k": 7}, {"n": 2, "k": 8}]"#));
        assert_eq!(order_matters(&a, &one, &two), None);
        let two = r(r#"[{"n": 2, "k": 5}, {"n": 1, "k": 6}]"#);
        assert_eq!(order_matters(&a, &one, &two).unwrap(), "xs[].n of m.S: undoing the last act first leaves [1, 2], undoing the first act first leaves [2, 1]");
    }

    #[test]
    fn what_counts_as_the_same() {
        let eq = |a: &str, b: &str| same(&parse(a).unwrap(), &parse(b).unwrap());
        assert!(eq("5.551115123125783e-17", "0"));
        assert!(eq("1000000000.1", "1000000000.2"));
        assert!(!eq("0.1", "0.2"));
        assert!(!eq("10000000000001", "10000000000002"));
        assert!(eq(r#"{"a": 1, "b": 2}"#, r#"{"b": 2, "a": 1}"#));
        assert!(eq("[[1, true], [2, false]]", "[[2, false], [1, true]]"));
        assert!(!eq("[1, 2]", "[2, 1]"));
        assert!(!eq("[[1, true]]", "[]"));
        assert!(!eq("null", "0"));
    }
}
