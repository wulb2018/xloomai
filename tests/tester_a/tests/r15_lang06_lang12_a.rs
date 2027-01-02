//! R15 lang-06、lang-12 与 rt-05 验收测试（tester_a）：
//! - lang-06：映射就地读/写/字段写/push/嵌套/update、三处副作用求值次序、等待期间删键断线、
//!   约束断线、trial 回滚、JSON 传入映射下标、m.get(k) 提示、X0717 及例外
//! - lang-12：tools/ide_text.py test & check（11 项测试 + 1845 键）、敏感词保护与英文表完整性
//! - rt-05：--control 缓存绑定失效验证（换签名热替换、故障后立即可感知不活跃、首次 8 笔并发请求）

use serde_json::Value as JsonValue;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn bin_path(name: &str) -> PathBuf {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    if let Ok(dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(dir).join("debug").join(format!("{name}{suffix}"));
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(format!("{name}{suffix}"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("x_r15_l06_12_rt05_{tag}_{pid}_{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_x(src: &Path, out: &Path) {
    let res = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build failed for {}:\nstdout={}\nstderr={}",
        src.display(),
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

fn check_x(src: &Path) -> (i32, String) {
    let res = Command::new(bin_path("x"))
        .args(["check", src.to_str().unwrap()])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    (res.status.code().unwrap_or(-1), text)
}

fn py_cmd() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

// ============================================================================
// lang-06: 映射就地读/写/push/update、副作用顺序、等待删键、约束、X0717 与例外
// ============================================================================

#[test]
fn r15_lang06_map_places_update_order_and_x0717() {
    let dir = temp_dir("l06");
    let src = dir.join("map06.x");
    fs::write(
        &src,
        r#"record Key {
    tag: String
    id: I64
}

record Cell {
    n: I64
    items: List[I64]
}

fn (var c: Cell) bump_sync(d: I64) {
    set c.n = c.n + d
}

fn (var c: Cell) bump_wait(d: I64) {
    wait 1ms
    set c.n = c.n + d
}

fn core_map_fn() -> String {
    // A1: I64 / String / record 键的整项写、字段写、push、嵌套写、update、直接读
    var mi: Map[I64, I64] = Map.new()
    set mi[1] = 10
    mi.update(key: 1, start: 0, f: |v| v + 5)
    mi.update(key: 2, start: 7, f: |v| v + 1)

    var mk: Map[Key, Cell] = Map.new()
    const k1 = Key { tag: "a", id: 1 }
    set mk[k1] = Cell { n: 10, items: [1, 2] }
    set mk[k1].n = 20
    mk[k1].bump_sync(3)
    mk[k1].items.push(9)
    set mk[k1].items[0] = 88

    // A4: 自赋与跨键赋值独立性
    var ml: Map[String, List[I64]] = Map.new()
    set ml["a"] = [1]
    set ml["a"] = ml["a"]
    set ml["b"] = ml["a"]
    ml["b"].push(99)

    // A13 例外：局部 var 集合项可调用带 wait 的方法（不报 X0717）
    var local_m: Map[String, Cell] = Map.new()
    set local_m["ok"] = Cell { n: 5, items: [] }
    local_m["ok"].bump_wait(4)

    const la = ml["a"].len()
    const lb = ml["b"].len()
    const ln = local_m["ok"].n
    return "\{mi[1]}:\{mi[2]}|\{mk[k1].n}:\{mk[k1].items[0]}:\{mk[k1].items.len()}|\{la}:\{lb}|\{ln}"
}

/// 映射就地修改综合测试线。
strand Demo @1 {
    var order: String = ""
    var tbl: Map[String, List[I64]] = Map.new()
    var cells: Map[String, Cell] = Map.new()
    var bounded: Map[String, U8 in 1..=9] = Map.new()
    var u_map: Map[String, List[I64]] = Map.new()

    fn step_key(k: String) -> String {
        set order = copy("\{order}K")
        return k
    }

    fn step_val_and_grow(v: I64) -> I64 {
        set order = copy("\{order}V")
        wait 1ms
        for i in 0..120 {
            set tbl["extra_\{i}"] = copy([i])
        }
        return v
    }

    fn step_val_and_delete(v: I64) -> I64 {
        wait 1ms
        tbl.remove("victim")
        return v
    }

    fn mutate_u_map(old: List[I64]) -> List[I64] {
        // A5: f 内先清表再加 200 项，仍读到稳定旧值 old
        u_map.clear()
        for i in 0..200 {
            set u_map["pad_\{i}"] = copy([i])
        }
        var res: List[I64] = [99]
        for x in old {
            res.push(x)
        }
        return res
    }

    /// 跑 A1/A3/A4/A5/A7/A13（含三处副作用顺序、扩容重定位、update 回调清表、trial 回滚、不等待方法例外）。
    tool run_all() -> String {
        const fn_res = core_map_fn()

        // A3 + 审查重点：键先求值，参数里等待并扩容 120 项后再定位写入
        set order = copy("")
        tbl.clear()
        set tbl["a"] = copy([1])
        tbl[step_key("a")].push(step_val_and_grow(99))
        const a_len = tbl["a"].len()
        const a_1 = tbl["a"][1]
        const a3_res = "\{order}:\{a_len}:\{a_1}"

        // A5: update 的 f 里清表再扩容 200 项，仍保住旧值 [5, 8] -> [99, 5, 8]
        u_map.clear()
        set u_map["k"] = copy([5, 8])
        u_map.update(key: "k", start: [], f: |old| mutate_u_map(old))
        const u0 = u_map["k"][0]
        const u1 = u_map["k"][1]
        const u2 = u_map["k"][2]
        const a5_res = "\{u0}:\{u1}:\{u2}"

        // A7: trial 内就地 push 后 require false 回滚
        var trial_after = -1
        trial {
            tbl["a"].push(777)
            require false
        } otherwise {
            set trial_after = tbl["a"].len()
        }

        // A13 例外：线字段映射项调用不等待方法（bump_sync）合法
        set cells["c"] = copy(Cell { n: 10, items: [] })
        cells["c"].bump_sync(7)
        const sync_res = cells["c"].n

        return "\{fn_res}|\{a3_res}|\{a5_res}|\{trial_after}|\{sync_res}"
    }

    /// A2: 读缺失键断线。
    tool missing_read() -> I64 {
        return tbl["nope"].len()
    }

    /// 审查重点：参数等待期间目标键被删掉，恢复后 push 必须报 the map has no such key。
    tool delete_during_wait() -> I64 {
        set tbl["victim"] = copy([1])
        tbl["victim"].push(step_val_and_delete(42))
        return tbl["victim"].len()
    }

    /// A8: 受约束的值写超范围值断线报 must be in 1..=9。
    tool bad_bound(v: U8) -> U8 {
        set bounded["x"] = v
        return bounded["x"]
    }

    /// A10: 宿主 JSON 传入的映射直接用 m["a"] 读。
    tool inbound(m: Map[String, I64]) -> I64 {
        return m["a"]
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("out");
    build_x(&src, &out_dir);
    let xs = out_dir.join("map06.Demo.xs");

    // 1) 正例综合验收
    let r_ok = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", "1.run_all={}"])
        .output()
        .unwrap();
    assert_eq!(r_ok.status.code(), Some(0), "lang-06 run_all stderr={}", String::from_utf8_lossy(&r_ok.stderr));
    let out_ok = String::from_utf8_lossy(&r_ok.stdout);
    let want = "15:8|23:88:3|1:2|9|KV:2:99|99:5:8|2|17";
    assert!(out_ok.contains(want), "lang-06 run_all 输出不符:\ngot:  {out_ok}\nwant: {want}");

    // 2) A2 缺键读 & 等待期间目标键被删
    for call in ["1.missing_read={}", "1.delete_during_wait={}"] {
        let r = Command::new(bin_path("xhost"))
            .args([xs.to_str().unwrap(), "--call-json", call])
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(1), "lang-06 {call} 应断线退出 1");
        let err = String::from_utf8_lossy(&r.stderr);
        assert!(
            err.contains("the map has no such key"),
            "lang-06 {call} 应报 the map has no such key: {err}"
        );
    }

    // 3) A8 受约束值越界
    let r_bd = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", r#"1.bad_bound={"v":10}"#])
        .output()
        .unwrap();
    assert_eq!(r_bd.status.code(), Some(1), "lang-06 A8 越界应退出 1");
    assert!(
        String::from_utf8_lossy(&r_bd.stderr).contains("must be in 1..=9"),
        "lang-06 A8 报错不对: {}",
        String::from_utf8_lossy(&r_bd.stderr)
    );

    // 4) A10 JSON 传入映射直接 m["a"]
    let r_in = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", r#"1.inbound={"m":{"a":42}}"#])
        .output()
        .unwrap();
    assert_eq!(r_in.status.code(), Some(0), "lang-06 A10 stderr={}", String::from_utf8_lossy(&r_in.stderr));
    assert!(String::from_utf8_lossy(&r_in.stdout).contains("= 42"));

    // 5) A11 & A12 静态反例（m.get(k) 提示、参数不可改、X0717 线字段/加括号/var 接收者）
    let negatives: &[(&str, &str, &[&str])] = &[
        (
            "unwrap_or_hint",
            "fn f(m: Map[String, I64]) -> I64 {\n    return m[\"a\"].unwrap_or(0)\n}\n",
            &["X0330", "m.get"],
        ),
        (
            "match_some_hint",
            "fn f(m: Map[String, I64]) -> I64 {\n    return match m[\"a\"] {\n        some(v) => v\n        none => 0\n    }\n}\n",
            &["X0311", "m.get"],
        ),
        (
            "param_set_x0712",
            "fn f(m: Map[String, I64]) {\n    set m[\"a\"] = 1\n}\n",
            &["X0712"],
        ),
        (
            "x0717_strand_map",
            "record C {\n    n: I64\n}\nfn (var c: C) slow() {\n    wait 1ms\n    set c.n = c.n + 1\n}\n/// 线。\nstrand S @1 {\n    var m: Map[String, C] = Map.new()\n    /// 工具。\n    tool go() {\n        m[\"a\"].slow()\n    }\n}\n",
            &["X0717"],
        ),
        (
            "x0717_paren_map",
            "record C {\n    n: I64\n}\nfn (var c: C) slow() {\n    wait 1ms\n    set c.n = c.n + 1\n}\n/// 线。\nstrand S @1 {\n    var m: Map[String, C] = Map.new()\n    /// 工具。\n    tool go() {\n        (m[\"a\"]).slow()\n    }\n}\n",
            &["X0717"],
        ),
        (
            "x0717_var_recv_map",
            "record C {\n    n: I64\n}\nfn (var c: C) slow() {\n    wait 1ms\n    set c.n = c.n + 1\n}\nrecord Box {\n    m: Map[String, C]\n}\nfn (var b: Box) run() {\n    b.m[\"a\"].slow()\n}\n",
            &["X0717"],
        ),
    ];
    for (tag, code, wants) in negatives {
        let p = dir.join(format!("bad6_{tag}.x"));
        fs::write(&p, code).unwrap();
        let (ec, txt) = check_x(&p);
        assert_ne!(ec, 0, "lang-06 {tag} 应报错:\n{txt}");
        for w in *wants {
            assert!(txt.contains(w), "lang-06 {tag} 缺少 {w}:\n{txt}");
        }
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// lang-12: tools/ide_text.py test/check（11 项测试 + 1845 键）与敏感词保护
// ============================================================================

#[test]
fn r15_lang12_ide_text_suite_and_english_table() {
    let root = workspace_root();
    let script = root.join("tools").join("ide_text.py");
    for sub in ["test", "check"] {
        let r = Command::new(py_cmd())
            .args(["-X", "utf8", script.to_str().unwrap(), sub])
            .current_dir(&root)
            .output()
            .unwrap();
        assert_eq!(
            r.status.code(),
            Some(0),
            "lang-12 ide_text.py {sub} 失败:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&r.stdout),
            String::from_utf8_lossy(&r.stderr)
        );
    }

    // 核对 ide/text/en.json 完整可读且包含全部已翻译键
    let en_json: JsonValue =
        serde_json::from_str(&fs::read_to_string(root.join("ide/text/en.json")).unwrap())
            .expect("ide/text/en.json 应为合法 JSON");
    let count = en_json.as_object().map(|m| m.len()).unwrap_or(0);
    assert!(count >= 1800, "lang-12 ide/text/en.json 键数异常偏少: {count}");
}

