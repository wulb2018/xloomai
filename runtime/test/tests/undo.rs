//! 测试宿主报告 `act` 撤销以后的字段（xir.md 14.5）。真的编译、真的跑 `xtest`，只看它最后一行的 JSON。
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const COUNTER: &str = include_str!("../../../spec/examples/counter.x");

/// 写了 `commutes`，撤销时却把旧值整个写回去。
const BOX: &str = r#"
/// 一个值。
interface Slot @1 {
    /// 换成 v。
    act put(v: I64) -> I64 commutes
}

/// 放一个值的线。
strand Box @1 {
    /// 放值。
    give slot: Slot@1
    var data: I64 = 0
    weave {
        provide slot = self
    }
    act put(v: I64) -> I64 commutes {
        forward {
            const old = data
            set data = v
            return old
        }
        backward(old) {
            set data = old
        }
    }
}

/// 放 1。
strand One @1 {
    /// 往这里放。
    need slot: Slot@1
    weave {
        const old = do slot.put(v: 1)
        log("\{old}")
    }
}

/// 放 2。
strand Two @1 {
    /// 往这里放。
    need slot: Slot@1
    weave {
        const old = do slot.put(v: 2)
        log("\{old}")
    }
}
"#;

/// 一个测试两种次序的结果：平时的，先做的先撤的。
fn run(name: &str, code: &str, test: &str) -> [Value; 2] {
    // 几个自测同时跑，各用各的目录。
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let turn = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("x-undo-{}-{turn}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("x.pack"), format!("pack {name} @1.0.0\n")).unwrap();
    let file = |end: &str| dir.join(format!("{name}{end}.x"));
    std::fs::write(file(""), code).unwrap();
    let uses = if test.contains("testing.") { "use std.testing\n\n" } else { "" };
    std::fs::write(file("_test"), format!("{uses}test \"t\" {{\n{test}\n}}\n")).unwrap();
    let p = x_sema::load_program(&[dir.to_str().unwrap()]).unwrap();
    let diags: Vec<String> = p.report.diags.iter().map(|d| d.diag.render(&d.file)).collect();
    assert!(diags.is_empty(), "{diags:#?}");
    let options = x_lower::Options {
        xir: x_xir::Version::V0_2,
        tests: true,
    };
    let low = x_lower::lower_with(&p, options);
    assert!(low.diags.is_empty() && low.invalid.is_empty());
    let mut image = PathBuf::new();
    for u in low.units.iter().filter(|u| !u.library) {
        let path = dir.join(format!("{}.xs", u.name));
        x_codegen::build(u, &path).unwrap();
        if u.test {
            image = path;
        }
    }
    let result = [&[][..], &["--undo", "first"]].map(|order| {
        let out = Command::new(env!("CARGO_BIN_EXE_xtest"))
            .arg(&image)
            .arg("--images")
            .arg(&dir)
            .args(["--test", "0"])
            .args(order)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let last = text.lines().last().expect("没有输出");
        serde_json::from_str::<Value>(last).unwrap()
    });
    std::fs::remove_dir_all(&dir).unwrap();
    for r in &result {
        assert_eq!(r["status"], "pass", "{r}");
    }
    result
}

fn act(strand: &str, start: Value, end: Value) -> Value {
    json!({"strand": strand, "start": start, "end": end})
}

#[test]
fn undone_twice() {
    let test = "    const c = weave Counter\n    expect do c.count.bump(by: 3) == 3\n    expect do c.count.bump(by: 4) == 7";
    let state = |value: i64, hits: i64| json!({"state": {"value": value, "hits": hits}});
    for r in run("counter", COUNTER, test) {
        assert_eq!(r["acts"], json!([act("counter.Counter", state(0, 0), state(0, 2))]));
        assert_eq!(r["swap"], true);
    }
    // 只做一次，换次序没有意义。只看不做的，没有东西可比。
    let test = "    const c = weave Counter\n    expect do c.count.bump(by: 3) == 3";
    assert_eq!(run("counter", COUNTER, test)[0]["swap"], false);
    let test = "    const c = weave Counter\n    expect c.count.value() == 0";
    assert_eq!(run("counter", COUNTER, test)[0]["acts"], json!([]));
}

/// `x build` 的镜像里没有字段表。
#[test]
fn only_for_tests() {
    let file = std::env::temp_dir().join("x-undo-plain.x");
    let text = file.to_str().unwrap();
    let p = x_sema::load_program_overlay(&[text], HashMap::from([(file.clone(), COUNTER.into())])).unwrap();
    for tests in [false, true] {
        let options = x_lower::Options {
            xir: x_xir::Version::V0_2,
            tests,
        };
        let low = x_lower::lower_with(&p, options);
        let fields = low.units.iter().filter_map(|u| u.strand.as_ref());
        assert_eq!(fields.map(|s| s.fields.len()).sum::<usize>(), usize::from(tests));
    }
}

#[test]
fn order_shows() {
    let data = |v: i64| json!({"data": v});
    let one = |end: i64| json!([act("slots.Box", data(0), data(end))]);
    // 测试直接做的，和两根线各做一次的。
    let direct = "    const b = weave Box\n    expect do b.slot.put(v: 1) == 0\n    expect do b.slot.put(v: 2) == 1";
    let lines = "    weave Box\n    weave One\n    weave Two";
    for (name, test) in [("直接", direct), ("线", lines)] {
        let [last, first] = run("slots", BOX, test);
        assert_eq!(last["acts"], one(0), "{name}");
        assert_eq!(first["acts"], one(1), "{name}");
        assert_eq!(last["swap"], true, "{name}");
    }
    // 不同时在的不算。
    let test = "    weave Box\n    const one = weave One\n    testing.remove(one)\n    weave Two";
    let [last, _] = run("slots", BOX, test);
    assert_eq!((&last["swap"], &last["acts"]), (&json!(false), &one(0)));
}

/// 依赖离开再回来：原来的值用最后一次激活的，`keep` 留着上一次的累计。
#[test]
fn provider_comes_back() {
    let give = "    give count: Count@1";
    assert!(COUNTER.contains(give));
    let code = COUNTER.replace(give, &format!("{give}\n    /// 有它才激活。\n    need base: Base@1"))
        + r#"
/// 底下的。
interface Base @1 {
    /// 多少。
    fn floor() -> I64
}

/// 底下的线。
strand Ground @1 {
    /// 底下的。
    give base: Base@1
    weave {
        provide base = self
    }
    fn floor() -> I64 {
        return 0
    }
}

/// 加 5。
strand User @1 {
    /// 往这里加。
    need count: Count@1
    weave {
        const now = do count.bump(by: 5)
        log("\{now}")
    }
}
"#;
    let state = |value: i64, hits: i64| json!({"state": {"value": value, "hits": hits}});
    // 用的线先织入、最后才有依赖；离开一次再回来。
    let test = "    weave User\n    const c = weave Counter\n    const g = weave Ground\n    expect c.count.value() == 5\n    testing.remove(g)\n    weave Ground\n    expect do c.count.bump(by: 2) == 7";
    for r in run("counter", &code, test) {
        assert_eq!(r["acts"], json!([act("counter.Counter", state(0, 1), state(0, 3))]));
        assert_eq!(r["swap"], true);
    }
}

/// 同一根线织入两份，各算各的；提前拆出的也有。
#[test]
fn twice_under_two_names() {
    let test = "    const a = weave Counter as left\n    const b = weave Counter as right\n    expect do a.count.bump(by: 1) == 1\n    expect do b.count.bump(by: 2) == 2\n    testing.remove(a)\n    expect do b.count.bump(by: 2) == 4";
    let state = |value: i64, hits: i64| json!({"state": {"value": value, "hits": hits}});
    for r in run("counter", COUNTER, test) {
        let want = [1, 2].map(|hits| act("counter.Counter", state(0, 0), state(0, hits)));
        assert_eq!(r["acts"], json!(want));
        assert_eq!(r["swap"], true);
    }
}

/// 各种类型的字段。织入体里做过的在“原来的值”里，它自己的撤销在记下“拆出之前”以后。
#[test]
fn every_kind_of_field() {
    let code = r#"
/// 一项。
record Item {
    name: String
    size: F64
}

/// 存东西。
interface Store @1 {
    /// 放进去。
    act add(name: String) commutes
}

/// 存东西的线。
strand Shelf @1 {
    /// 存东西。
    give store: Store@1
    var items: List[Item] = []
    var last: Option[Item] = none
    var by_name: Map[String, I64] = Map.new()
    var by_size: Map[I64, Bool] = Map.new()
    var ready: Bool = false
    keep total: U8 = 0

    weave {
        do add(name: "底")
        set ready = true
        provide store = self
    }

    act add(name: String) commutes {
        forward {
            items.push(copy(Item { name: name, size: 0.5 }))
            set last = copy(some(Item { name: name, size: 0.5 }))
            by_name.insert(key: copy(name), value: items.len())
            by_size.insert(key: items.len(), value: true)
            set total = total + 1
        }
        backward {
            const gone = items.pop()
            log("\{gone.is_some()}")
            const old = by_name.remove(key: name)
            log("\{old.is_some()}")
            set total = total - 1
        }
    }
}
"#;
    let test = "    const s = weave Shelf\n    do s.store.add(name: \"上\")\n    do s.store.add(name: \"顶\")";
    let [r, _] = run("shelf", code, test);
    let item = |name: &str| json!({"name": name, "size": 0.5});
    let start = json!({
        "items": [item("底")], "last": item("底"), "by_name": {"底": 1}, "by_size": [[1, true]], "ready": true, "total": 1,
    });
    let end = json!({
        "items": [item("底")], "last": item("顶"), "by_name": {"底": 1}, "by_size": [[1, true], [2, true], [3, true]], "ready": true, "total": 1,
    });
    assert_eq!(r["acts"], json!([act("shelf.Shelf", start, end)]));
}
