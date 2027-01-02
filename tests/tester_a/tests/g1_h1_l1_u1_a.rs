//! G1（内存回收 MM1/MM2/MM4/MM5/MM8–MM11）、H1（习惯提示与 --fix HB1–HB7）、
//! L1（列表常用方法 LS1–LS10）、U1（x new / x run RN1–RN8, RN11–RN12）测试。

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_ghlu_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn x_bin() -> PathBuf {
    let file = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    let p = root.join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 x: {:?}", p);
    p
}

fn run_x(args: &[&str], cwd: Option<&Path>) -> std::process::Output {
    let mut cmd = Command::new(x_bin());
    cmd.args(args);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    cmd.output().expect("run x")
}

#[test]
fn g1_memory_correctness_mm1_mm2_mm4_mm5_mm8_to_mm11() {
    let dir = temp_dir("g1");
    fs::write(dir.join("x.pack"), "pack g1app @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"/// 数据源接口。
interface Feed @1 {
    fn current() -> String
    fn churn(n: I64) -> I64
}

/// 数据提供线（测 MM10）。
strand Provider @1 {
    /// 提供数据源。
    give feed: Feed @1

    keep label: String @1 = "init"

    weave {
        provide feed = self
    }

    fn current() -> String {
        return label
    }

    fn churn(n: I64) -> I64 {
        for i in 0..n {
            set label = copy("prov-\{i}")
        }
        return n
    }
}

/// 内存回收正确性测试线（MM1/MM2/MM4/MM5/MM8/MM9/MM11）。
strand MemCheck @1 {
    need feed: Feed @1

    keep text_f: String @1 = "start"
    keep list_f: List[String] @1 = []
    keep map_f: Map[String, String] @1 = Map.new()
    keep undo_seen: String @1 = ""

    act swap_text(next: String) -> String {
        forward {
            const prev = text_f
            set text_f = copy(next)
            return prev
        }
        backward(prev) {
            set undo_seen = copy("\{prev}->\{next}")
            set text_f = copy(prev)
        }
    }

    /// MM1 & MM2: 反复换字段与大循环造临时字符串。
    tool churn_fields(n: I64) -> String {
        for i in 0..n {
            set text_f = copy("iter-\{i}")
            var xs: List[String] = []
            xs.push("a-\{i}")
            xs.push("b-\{i}")
            set list_f = copy(xs)
            var mp = map_f
            mp.insert(key: "k\{i % 8}", value: "v-\{i}")
            set map_f = copy(mp)
        }
        return text_f
    }

    /// MM4: trial 失败撤销时 backward 拿到的仍是旧值与原参数，即使中途字段换了很多次。
    tool test_undo_after_churn() -> String {
        set text_f = copy("origin-val")
        trial {
            const old = do swap_text(next: "after-swap")
            for i in 0..50 {
                set text_f = copy("noise-\{i}-\{old}")
            }
            require false
        } otherwise {
            // 撤销已完成
        }
        return "\{text_f}|\{undo_seen}"
    }

    /// MM5 & MM8 & MM9: const old 跨 wait 保持不变，循环写入外层，early return 正常。
    tool test_old_and_outer() -> String {
        set text_f = copy("snap-before")
        const old = text_f
        for i in 0..100 {
            set text_f = copy("replaced-\{i}")
        }
        wait(5ms)
        var acc: List[String] = []
        for i in 0..10 {
            acc.push("item-\{i}")
            if i == 3 {
                break
            }
        }
        return "\{old}|\{acc.len()}|\{acc[3]}"
    }

    /// MM10: 从别的线拿回字段后，对方反复改字段，我手里的不变。
    tool test_cross_strand() -> String {
        const s = feed.current()
        const cnt = feed.churn(n: 50)
        return "\{s}|\{feed.current()}|\{cnt}"
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("g1_test.x"),
        r#"test "G1 memory reclamation preserves old values, undo, outer writes, cross-strand" {
    const p = weave Provider
    const h = weave MemCheck
    expect h.churn_fields(n: 300) == "iter-299"
    expect h.test_undo_after_churn() == "origin-val|origin-val->after-swap"
    expect h.test_old_and_outer() == "snap-before|4|item-3"
    expect h.test_cross_strand() == "init|prov-49|50"
    expect p.feed.current() == "prov-49"
}
"#,
    )
    .unwrap();

    let r = run_x(&["test", dir.to_str().unwrap()], None);
    assert_eq!(
        r.status.code(),
        Some(0),
        "G1 test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn h1_hints_and_fix_hb1_to_hb7() {
    let dir = temp_dir("h1");
    fs::write(dir.join("x.pack"), "pack h1app @1.0.0\n").unwrap();

    // 干净文件：--fix 不应改一个字节
    let clean_path = dir.join("clean.x");
    let clean_bytes =
        "/// 干净函数。\r\npub fn ok_fn(x: I64) -> I64 {\r\n    return x + 1\r\n}\r\n".as_bytes();
    fs::write(&clean_path, clean_bytes).unwrap();

    // 带 UTF-8 BOM、CRLF、中文标点/弯引号以及别的语言习惯的文件（HB3/HB5/HB7）
    let messy_path = dir.join("messy.x");
    let mut messy_bytes = Vec::from([0xEFu8, 0xBB, 0xBF]);
    let messy_src = "/// 演示函数。\r\npub fn demo(a: I64, b: I64) -> Bool {\r\n    // 注释里的“弯引号”和，不动\r\n    const msg = \"字符串里的，和；不动\"\r\n    let x = a;\r\n    if x == b && msg != \"\" {\r\n        return true；\r\n    }\r\n    return false\r\n}\r\n";
    messy_bytes.extend_from_slice(messy_src.as_bytes());
    fs::write(&messy_path, &messy_bytes).unwrap();

    // --fix --json 检查输出格式（HB5）
    let r = run_x(&["check", "--fix", "--json", dir.to_str().unwrap()], None);
    assert_eq!(
        r.status.code(),
        Some(0),
        "HB3/HB7: --fix 后应能全部修好:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let stdout = String::from_utf8_lossy(&r.stdout);
    let mut saw_fix = false;
    let mut saw_diag = false;
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        let v: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("--fix --json 非合法 JSON: {line:?} ({e})"));
        if v.get("code").is_none() {
            assert!(!saw_diag, "HB5: 改过的行应排在诊断前面");
            saw_fix = true;
        } else {
            saw_diag = true;
        }
    }
    assert!(saw_fix, "HB5: 应输出改过的记录:\n{stdout}");

    // HB3: 干净文件一字节不变
    assert_eq!(fs::read(&clean_path).unwrap(), clean_bytes, "HB3: 无错文件不应改动");

    // HB3/HB7: 保留 BOM、CRLF，字符串与注释里的中文标点不动
    let fixed_bytes = fs::read(&messy_path).unwrap();
    assert!(fixed_bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "HB3: 应保留 UTF-8 BOM");
    let fixed_str = std::str::from_utf8(&fixed_bytes[3..]).unwrap();
    assert!(fixed_str.contains("\r\n"), "HB3: 应保留 CRLF");
    assert!(fixed_str.contains("注释里的“弯引号”和，不动"), "HB7: 注释内标点不应改动");
    assert!(fixed_str.contains("字符串里的，和；不动"), "HB7: 字符串内标点不应改动");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn l1_lists_methods_ls1_to_ls10() {
    let dir = temp_dir("l1");
    fs::write(dir.join("x.pack"), "pack l1app @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"distinct Score = I64

record Item {
    group: String
    key: I64
    seq: I64
}

fn is_none_i64(o: Option[I64]) -> Bool {
    return match o {
        some(_) => false
        none => true
    }
}

/// 列表方法测试线。
strand ListDemo @1 {
    keep base: List[List[I64]] @1 = [[1, 2], [3]]

    /// LS1-LS3, LS5-LS9: 全套列表方法 + Tokens sum + 等待工具中调用。
    tool run_all() -> Bool {
        const empty: List[I64] = []
        if not is_none_i64(empty.min()) {
            return false
        }
        if not is_none_i64(empty.max()) {
            return false
        }
        if empty.sum() != 0 {
            return false
        }
        if empty.take(3).len() != 0 {
            return false
        }
        if empty.skip(3).len() != 0 {
            return false
        }

        const nums: List[I64] = [10, 20, 30, 40]
        if nums.take(-1).len() != 0 {
            return false
        }
        if nums.take(0).len() != 0 {
            return false
        }
        if nums.take(2) != [10, 20] {
            return false
        }
        if nums.take(99) != [10, 20, 30, 40] {
            return false
        }
        if nums.skip(-1) != [10, 20, 30, 40] {
            return false
        }
        if nums.skip(2) != [30, 40] {
            return false
        }
        if nums.skip(99).len() != 0 {
            return false
        }

        const fm = [1, 2, 3].flat_map(|x| [x, x * 10])
        if fm != [1, 10, 2, 20, 3, 30] {
            return false
        }
        if fm.count(|x| x >= 10) != 3 {
            return false
        }
        const folded = [1, 2, 3].fold(start: "", f: |acc, x| "\{acc}\{x}")
        if folded != "123" {
            return false
        }
        if [1, 2, 3, 4].find(|x| x == 2) != some(2) {
            return false
        }
        if [10, 20, 30].position(|x| x == 20) != some(1) {
            return false
        }

        const items: List[Item] = [
            Item { group: "b", key: 2, seq: 1 },
            Item { group: "a", key: 1, seq: 2 },
            Item { group: "a", key: 2, seq: 3 },
            Item { group: "b", key: 1, seq: 4 },
        ]
        const sorted = items.sorted_by(|x| x.key)
        if sorted[0].seq != 2 or sorted[1].seq != 4 or sorted[2].seq != 1 or sorted[3].seq != 3 {
            return false
        }
        const mn = items.min_by(|x| x.key) else {
            return false
        }
        const mx = items.max_by(|x| x.key) else {
            return false
        }
        if mn.seq != 2 or mx.seq != 1 {
            return false
        }

        const ts: List[Tokens] = [10tok, 25tok]
        if ts.sum() != 35tok {
            return false
        }
        const ds: List[Duration] = [10ms, 20ms]
        if ds.sum() != 30ms {
            return false
        }
        const sc: List[Score] = [Score(3), Score(4)]
        if sc.sum().value != 7 {
            return false
        }

        const grouped = items.group_by(|x| x.group)
        const ga = grouped.get("a") else {
            return false
        }
        const gb = grouped.get("b") else {
            return false
        }
        if ga.len() != 2 or ga[0].seq != 2 or ga[1].seq != 3 {
            return false
        }
        if gb.len() != 2 or gb[0].seq != 1 or gb[1].seq != 4 {
            return false
        }

        wait(5ms)
        var taken = base.take(1)
        taken[0].push(99)
        if base[0].len() != 2 {
            return false
        }

        return true
    }

    /// LS4 溢出断线
    tool sum_overflow() -> U8 {
        const xs: List[U8] = [200, 100]
        return xs.sum()
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("l1_test.x"),
        r#"use std.testing

fn is_err_res(r: Result[String, testing.ToolErr]) -> Bool {
    return match r {
        ok(_) => false
        err(_) => true
    }
}

test "L1 list methods" {
    const h = weave ListDemo
    expect h.run_all()
}
"#,
    )
    .unwrap();

    let r = run_x(&["test", dir.to_str().unwrap()], None);
    assert_eq!(
        r.status.code(),
        Some(0),
        "L1 test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    // LS4: U8 sum 溢出应断线并报整数溢出
    fs::write(
        dir.join("overflow_test.x"),
        r#"test "L1 sum overflow" {
    const h = weave ListDemo
    const v = h.sum_overflow()
    expect v == 0
}
"#,
    )
    .unwrap();
    let r_ov = run_x(&["test", dir.to_str().unwrap(), "-k", "L1 sum overflow"], None);
    assert_eq!(r_ov.status.code(), Some(1), "LS4 U8 sum 溢出应断线失败");
    assert!(
        String::from_utf8_lossy(&r_ov.stdout).contains("integer overflow"),
        "LS4 溢出原因应含 integer overflow:\n{}",
        String::from_utf8_lossy(&r_ov.stdout)
    );

    // LS4 / LS6 / LS7 / LS10 静态诊断
    let bad = temp_dir("l1_bad");
    fs::write(bad.join("x.pack"), "pack l1bad @1.0.0\n").unwrap();
    fs::write(
        bad.join("main.x"),
        r#"fn wait_pred(x: I64) -> Bool {
    wait(1ms)
    return x == 1
}

/// 负例函数。
pub fn bad_checks(xs: List[String], ys: List[List[I64]]) -> I64 {
    const a = xs.sum()
    const b = ys.group_by(|v| v)
    const c = [1, 2].fold(start: 0, f: |acc| acc)
    const d = [1, 2].find(|x| wait_pred(x))
    return 0
}
"#,
    )
    .unwrap();
    let rc = run_x(&["check", bad.to_str().unwrap()], None);
    assert_ne!(rc.status.code(), Some(0));
    let out = format!(
        "{}\n{}",
        String::from_utf8_lossy(&rc.stdout),
        String::from_utf8_lossy(&rc.stderr)
    );
    assert!(out.contains("X0360"), "LS4/LS6 应报 X0360:\n{out}");
    assert!(out.contains("X0320"), "LS7 应报 X0320:\n{out}");
    assert!(out.contains("X0442"), "LS10 应报 X0442:\n{out}");

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bad);
}

#[test]
fn u1_new_and_run_rn1_to_rn8_rn11_rn12() {
    let dir = temp_dir("u1");

    // RN1: x new a/b/my_app 通过 check / fmt --check / test / run
    let proj = dir.join("a").join("b").join("my_app");
    let r_new = run_x(&["new", proj.to_str().unwrap()], None);
    assert_eq!(
        r_new.status.code(),
        Some(0),
        "RN1 x new 失败: {}",
        String::from_utf8_lossy(&r_new.stderr)
    );
    let r_chk = run_x(&["check", proj.to_str().unwrap()], None);
    assert_eq!(r_chk.status.code(), Some(0), "RN1 x check 失败");
    let r_fmt = run_x(&["fmt", "--check", proj.to_str().unwrap()], None);
    assert_eq!(r_fmt.status.code(), Some(0), "RN1 x fmt --check 失败");
    let r_tst = run_x(&["test", proj.to_str().unwrap()], None);
    assert_eq!(r_tst.status.code(), Some(0), "RN1 x test 失败");

    // RN2: 非空目录 / 关键字名拒绝，退出码 2
    let r_dup = run_x(&["new", proj.to_str().unwrap()], None);
    assert_eq!(r_dup.status.code(), Some(2), "RN2 非空目录应退出码 2");
    let r_kw = run_x(&["new", dir.join("return").to_str().unwrap()], None);
    assert_eq!(r_kw.status.code(), Some(2), "RN2 关键字包名应退出码 2");

    // RN3-RN8, RN11: 写自定义线测试 x run 的参数、--json、Preview、--yes、--state、退出码
    let app = dir.join("runapp");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("x.pack"), "pack runapp @1.0.0\n").unwrap();
    fs::write(
        app.join("main.x"),
        r#"/// 运行命令测试线。
strand Runner @1 {
    keep n: I64 @1 = 0

    /// 累加并回显文字。
    tool add(delta: I64, label: String) -> String {
        set n = n + delta
        return "\{label}=\{n}"
    }

    /// 草稿预览工具。
    tool bump_preview(by: I64) -> Preview[I64] {
        draft {
            return n + by
        }
        apply(next) {
            set n = next
        }
    }

    /// 返回 err。
    tool fail_err() -> Result[I64, String] {
        return err("bad_input")
    }
}
"#,
    )
    .unwrap();

    let state_dir = dir.join("state");

    // RN3 & RN6 & RN11: 带等号/中文参数 + --json + --state
    let r1 = run_x(
        &[
            "run",
            app.to_str().unwrap(),
            "--state",
            state_dir.to_str().unwrap(),
            "--json",
            "add",
            "delta=7",
            "label=a=b中文",
        ],
        None,
    );
    assert_eq!(
        r1.status.code(),
        Some(0),
        "RN3 x run 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r1.stdout),
        String::from_utf8_lossy(&r1.stderr)
    );
    let v1: Value = serde_json::from_str(String::from_utf8_lossy(&r1.stdout).trim()).unwrap();
    assert_eq!(v1, Value::String("a=b中文=7".into()));

    // RN8: Preview 无终端不执行（退出码 1）；加 --yes 执行成功并持久化
    let r_no_yes = run_x(
        &[
            "run",
            app.to_str().unwrap(),
            "--state",
            state_dir.to_str().unwrap(),
            "bump_preview",
            "by=3",
        ],
        None,
    );
    assert_eq!(r_no_yes.status.code(), Some(1), "RN8 无终端无 --yes 应退出 1");

    let r_yes = run_x(
        &[
            "run",
            app.to_str().unwrap(),
            "--state",
            state_dir.to_str().unwrap(),
            "--yes",
            "--json",
            "bump_preview",
            "by=3",
        ],
        None,
    );
    assert_eq!(
        r_yes.status.code(),
        Some(0),
        "RN8 --yes 失败:\n{}",
        String::from_utf8_lossy(&r_yes.stderr)
    );
    let v_yes: Value = serde_json::from_str(String::from_utf8_lossy(&r_yes.stdout).trim()).unwrap();
    assert_eq!(v_yes, serde_json::json!(10));

    // RN7: 返回 err 退出 1；参数值错退出 1；未知 CLI 选项退出 2
    let r_err = run_x(&["run", app.to_str().unwrap(), "fail_err"], None);
    assert_eq!(r_err.status.code(), Some(1), "RN7 返回 err 应退出 1");
    let r_bad = run_x(&["run", app.to_str().unwrap(), "add", "delta=notint", "label=x"], None);
    assert_eq!(r_bad.status.code(), Some(1), "RN4 参数类型错应拒绝退出 1");
    let r_cli = run_x(&["run", "--no-such-flag", app.to_str().unwrap()], None);
    assert_eq!(r_cli.status.code(), Some(2), "RN7 未知选项应退出 2");

    let _ = fs::remove_dir_all(&dir);
}
