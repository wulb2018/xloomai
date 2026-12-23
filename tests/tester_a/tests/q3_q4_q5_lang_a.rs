//! Q3（范围与长度限制 LM1–LM4, LM6–LM7）、Q4（循环拼字符串 AP1–AP5）、Q5（Bytes/round/TA1）测试。

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_q345_{tag}_{}_{n}",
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

fn run_x_test(dir: &std::path::Path) {
    let r = Command::new(x_bin())
        .args(["test", dir.to_str().unwrap()])
        .output()
        .expect("run x test");
    assert_eq!(
        r.status.code(),
        Some(0),
        "x test {:?} 失败:\nstdout={}\nstderr={}",
        dir,
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

#[test]
fn q3_limits_lm1_to_lm4_lm6_lm7() {
    let dir = temp_dir("q3");
    fs::write(dir.join("x.pack"), "pack q3app @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"distinct Percent = I64 in 0..=100

record Boxed {
    n: U8 in 1..10
    tag: String len 1..=3
    items: List[I64 in 0..=5] len 0..=2
}

/// 限制测试线。
strand LimitDemo @1 {
    keep score: Percent @1 = Percent(10)

    /// 正常边界与嵌套。
    tool valid_all() -> I64 {
        const p = Percent(100)
        var s: String len 1..=3 = "你好👍"
        set s = "a"
        var xs: List[I64] len 0..=2 = []
        xs.push(1)
        xs.push(2)
        const popped = xs.pop()
        const b = Boxed { n: 9, tag: "中文", items: [0, 5] }
        set score = p
        const bonus = match popped {
            some(_) => 0
            none => 1
        }
        return score.value + widen(b.n) + xs.len() + s.len() + bonus
    }

    /// 越界 const。
    tool bad_const(v: I64) -> I64 {
        const p: I64 in 1..=5 = v
        return p
    }

    /// 越界 keep set。
    tool bad_keep(v: I64) -> I64 {
        set score = Percent(v)
        return score.value
    }

    /// String len 按字数（4 个汉字超过 1..=3）。
    tool bad_str_len(s: String) -> String {
        const t: String len 1..=3 = s
        return t
    }

    /// List push 超出 len 限制。
    tool bad_list_push() -> I64 {
        var xs: List[I64] len 0..=2 = [1, 2]
        xs.push(3)
        return xs.len()
    }

    /// 记录字段越界（半开 1..10 不含 10）。
    tool bad_record_field(n: U8) -> U8 {
        const b = Boxed { n: n, tag: "ok", items: [] }
        return b.n
    }

    /// 返回值越界。
    tool bad_return(v: I64) -> I64 {
        return checked_ret(v: v)
    }

    /// wait 之后检查。
    tool bad_after_wait(v: I64) -> I64 {
        wait(5ms)
        const x: I64 in 0..=10 = v
        return x
    }
}

fn checked_ret(v: I64) -> I64 in 1..=10 {
    return v
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("limits_test.x"),
        r#"test "valid bounds pass" {
    const h = weave LimitDemo
    expect h.valid_all() == 111
}

test "bad_const" {
    const h = weave LimitDemo
    expect h.bad_const(v: 6) == 0
}

test "bad_keep" {
    const h = weave LimitDemo
    expect h.bad_keep(v: 101) == 0
}

test "bad_str_len" {
    const h = weave LimitDemo
    expect h.bad_str_len(s: "一二三四") == ""
}

test "bad_list_push" {
    const h = weave LimitDemo
    expect h.bad_list_push() == 0
}

test "bad_record_field" {
    const h = weave LimitDemo
    expect h.bad_record_field(n: 10) == 0
}

test "bad_return" {
    const h = weave LimitDemo
    expect h.bad_return(v: 0) == 0
}

test "bad_after_wait" {
    const h = weave LimitDemo
    expect h.bad_after_wait(v: 11) == 0
}
"#,
    )
    .unwrap();

    // 正常边界通过
    let ok_r = Command::new(x_bin())
        .args(["test", dir.to_str().unwrap(), "-k", "valid bounds pass"])
        .output()
        .unwrap();
    assert_eq!(
        ok_r.status.code(),
        Some(0),
        "valid bounds pass 失败:\n{}",
        String::from_utf8_lossy(&ok_r.stdout)
    );

    // 每种越界都断线并说明名字与范围（LM1-LM4, LM6-LM7）
    for (case, expected) in [
        ("bad_const", "1..=5"),
        ("bad_keep", "0..=100"),
        ("bad_str_len", "1..=3"),
        ("bad_list_push", "0..=2"),
        ("bad_record_field", "1..10"),
        ("bad_return", "1..=10"),
        ("bad_after_wait", "0..=10"),
    ] {
        let r = Command::new(x_bin())
            .args(["test", dir.to_str().unwrap(), "-k", case])
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(1), "Q3 {case} 应断线失败");
        let out = String::from_utf8_lossy(&r.stdout);
        assert!(
            out.contains(expected),
            "Q3 {case} 原因应含范围 {expected}，实际:\n{out}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn q4_append_ap1_to_ap5() {
    let dir = temp_dir("q4");
    fs::write(dir.join("x.pack"), "pack q4app @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"/// 拼字符串测试线。
strand Appender @1 {
    /// AP1: 拼 2 万行。
    tool build_many(n: I64) -> I64 {
        var s = ""
        for i in 0..n {
            set s = "\{s}row-\{i}\n"
        }
        return s.bytes().len()
    }

    /// AP2 & AP3: 别名不变、自己拼自己、中文、空串。
    tool alias_and_self() -> String {
        var s = "你好"
        const snap1 = s
        var seen: List[String] = []
        seen.push(s)
        set s = "\{s}世界"
        var other = snap1
        set other = "\{other}!"
        set s = "\{s}\{s}"
        set s = "\{s}"
        return "\{snap1}|\{seen[0]}|\{other}|\{s}"
    }

    /// AP4: trial 失败走 otherwise 与 together 并发拼。
    tool trial_and_together() -> String {
        var s = "base"
        trial {
            set s = "\{s}-try"
            require false
        } otherwise {
            set s = "\{s}-alt"
        }
        const pair = together {
            a: grow(prefix: "A", n: 5)
            b: grow(prefix: "B", n: 5)
        }
        return "\{s}:\{pair.a}:\{pair.b}"
    }
}

fn grow(prefix: String, n: I64) -> String {
    var out = ""
    for i in 0..n {
        wait(1ms)
        set out = "\{out}\{prefix}\{i}"
    }
    return out
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("append_test.x"),
        r#"test "Q4 fast append, alias isolation, self-concat, trial & together" {
    const h = weave Appender
    const total_bytes = h.build_many(n: 20000)
    expect total_bytes > 100000
    expect h.alias_and_self() == "你好|你好|你好!|你好世界你好世界"
    expect h.trial_and_together() == "base-try-alt:A0A1A2A3A4:B0B1B2B3B4"
}
"#,
    )
    .unwrap();

    run_x_test(&dir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn q5_bytes_round_and_qualified_type_args() {
    let dir = temp_dir("q5");
    fs::write(dir.join("x.pack"), "pack q5app @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.text
use std.json
use std.net

fn is_none_u8(o: Option[U8]) -> Bool {
    return match o {
        some(_) => false
        none => true
    }
}

fn is_none_str(o: Option[String]) -> Bool {
    return match o {
        some(_) => false
        none => true
    }
}

fn is_none_i64(o: Option[I64]) -> Bool {
    return match o {
        some(_) => false
        none => true
    }
}

/// Bytes、round 与方括号带模块名类型测试线。
strand Q5Demo @1 {
    keep saved: Bytes @1 = Bytes.of([])

    /// BY1-BY4: get/slice/find/of/join/list/copy
    tool test_bytes() -> Bool {
        const b = "你好AB".bytes()
        const g6 = b.get(6) else {
            return false
        }
        if g6 != 65 {
            return false
        }
        if not is_none_u8(b.get(99)) {
            return false
        }
        if not is_none_u8(b.get(-1)) {
            return false
        }

        const half = b.slice(start: 0, end: 2)
        if not is_none_str(text.decode(half)) {
            return false
        }
        const ab = b.slice(start: 6, end: 8)
        const dec = text.decode(ab) else {
            return false
        }
        if dec != "AB" {
            return false
        }
        if b.slice(start: 5, end: 2).len() != 0 {
            return false
        }
        if b.slice(start: -5, end: 100).len() != b.len() {
            return false
        }

        const pos = b.find("好".bytes()) else {
            return false
        }
        if pos != 3 {
            return false
        }
        if not is_none_i64(b.find("ZZ".bytes())) {
            return false
        }
        const empty_pos = b.find(Bytes.of([])) else {
            return false
        }
        if empty_pos != 0 {
            return false
        }

        var raw = ab.list()
        const b2 = Bytes.of(raw)
        raw.push(67)
        if b2.len() != 2 {
            return false
        }
        const joined = Bytes.join([b2, "!".bytes()])
        set saved = copy(joined.slice(start: 0, end: 3))
        return text.decode(saved) == some("AB!")
    }

    /// RO1: round 远离 0
    tool test_round() -> Bool {
        const r1 = round(0.5) else {
            return false
        }
        const r2 = round(1.5) else {
            return false
        }
        const r3 = round(2.5) else {
            return false
        }
        const r4 = round(-0.5) else {
            return false
        }
        const r5 = round(-2.5) else {
            return false
        }
        const r6 = round(0.49999999999999994) else {
            return false
        }
        const f32_v: F32 = 1.5
        const f32_r = round(f32_v) else {
            return false
        }
        const inf_bad = match round(1.0 / 0.0) {
            ok(_) => false
            err(_) => true
        }
        const nan_bad = match round(0.0 / 0.0) {
            ok(_) => false
            err(_) => true
        }
        return r1 == 1 and r2 == 2 and r3 == 3 and r4 == -1 and r5 == -3 and r6 == 0 and f32_r == 2 and inf_bad and nan_bad
    }

    /// TA1: 方括号里带模块名的类型
    tool test_ta1() -> Bool {
        const one = json.decode[net.Header]("{\"name\":\"X-Test\",\"value\":\"ok\"}") else {
            return false
        }
        const many = json.decode[List[net.Header]]("[{\"name\":\"A\",\"value\":\"1\"}]") else {
            return false
        }
        return one.name == "X-Test" and many.len() == 1 and many[0].value == "1"
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("q5_test.x"),
        r#"test "Q5 bytes, round away from zero, qualified type args" {
    const h = weave Q5Demo
    expect h.test_bytes()
    expect h.test_round()
    expect h.test_ta1()
}
"#,
    )
    .unwrap();

    run_x_test(&dir);

    // BY4 负例：slice 存 keep 不写 copy 报 X0710
    let bad_copy_dir = temp_dir("q5_bad_copy");
    fs::write(bad_copy_dir.join("x.pack"), "pack q5bad1 @1.0.0\n").unwrap();
    fs::write(
        bad_copy_dir.join("main.x"),
        r#"/// 负例线。
strand BadCopy @1 {
    keep buf: Bytes @1 = Bytes.of([])

    /// 缺 copy。
    tool bad_copy(b: Bytes) {
        set buf = b.slice(start: 0, end: 1)
    }
}
"#,
    )
    .unwrap();
    let r1 = Command::new(x_bin())
        .args(["check", bad_copy_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(r1.status.code(), Some(0));
    let out1 = format!(
        "{}\n{}",
        String::from_utf8_lossy(&r1.stdout),
        String::from_utf8_lossy(&r1.stderr)
    );
    assert!(out1.contains("X0710"), "BY4 缺 copy 应报 X0710:\n{out1}");

    // TA1 负例：写错类型名报 X0170
    let bad_type_dir = temp_dir("q5_bad_type");
    fs::write(bad_type_dir.join("x.pack"), "pack q5bad2 @1.0.0\n").unwrap();
    fs::write(
        bad_type_dir.join("main.x"),
        r#"use std.json
use std.net

/// 负例线。
strand BadType @1 {
    /// 写错类型名。
    tool bad_type(s: String) -> Bool {
        const v = json.decode[net.NoSuchType](s)
        return match v {
            ok(_) => true
            err(_) => false
        }
    }
}
"#,
    )
    .unwrap();
    let r2 = Command::new(x_bin())
        .args(["check", bad_type_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(r2.status.code(), Some(0));
    let out2 = format!(
        "{}\n{}",
        String::from_utf8_lossy(&r2.stdout),
        String::from_utf8_lossy(&r2.stderr)
    );
    assert!(out2.contains("X0170"), "TA1 写错类型名应报 X0170:\n{out2}");

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bad_copy_dir);
    let _ = fs::remove_dir_all(&bad_type_dir);
}
