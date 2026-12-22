//! I2 两份手册（MN2、MN4）与 T4 D7（测试文件里有工具的假线）回归测试。

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    let exe = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_mn_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- MN4: X0103 以 `_` 开头的名字的提示和 fix ---

#[test]
fn i2_mn4_x0103_leading_underscore_fixes() {
    let dir = temp_dir("mn4");
    let src = dir.join("u.x");
    fs::write(
        &src,
        r#"fn demo() -> I64 {
    const _i = 1
    const __oldValue = 2
    const _test = 3
    const _1 = 4
    return _i + __oldValue + _test + _1
}
"#,
    )
    .unwrap();

    let r = Command::new(x_bin())
        .args(["check", "--json"])
        .arg(&src)
        .output()
        .unwrap();
    let diags: Vec<Value> = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();

    let by_line = |line: u64| -> &Value {
        diags
            .iter()
            .find(|d| d["code"] == "X0103" && d["line"] == line)
            .unwrap_or_else(|| panic!("第 {line} 行应报 X0103: {diags:?}"))
    };

    // _i -> fix "i"
    let d2 = by_line(2);
    assert_eq!(d2["fix"]["replace"], "i", "_i 的 fix 应为 i: {d2}");

    // __oldValue -> fix "old_value"
    let d3 = by_line(3);
    assert_eq!(
        d3["fix"]["replace"], "old_value",
        "__oldValue 的 fix 应为 old_value: {d3}"
    );

    // _test（去掉 _ 后是关键字）-> 无 fix
    let d4 = by_line(4);
    assert!(d4["fix"].is_null(), "_test 不应有 fix: {d4}");

    // _1（没有字母）-> 无 fix
    let d5 = by_line(5);
    assert!(d5["fix"].is_null(), "_1 不应有 fix: {d5}");

    let _ = fs::remove_dir_all(&dir);
}

// --- MN2: SKILL.md 对照表与“X 里没有的东西”左右对照 ---

#[test]
fn i2_mn2_skill_forbidden_vs_valid_pairs() {
    let dir = temp_dir("mn2");
    let x = x_bin();

    let pairs: &[(&str, &str, &str)] = &[
        (
            "assign_set",
            "fn f() -> I64 {\n    var x = 1\n    x = 2\n    return x\n}\n",
            "fn f() -> I64 {\n    var x = 1\n    set x = 2\n    return x\n}\n",
        ),
        (
            "mixed_ops",
            "fn f(a: I64, b: I64, c: I64) -> I64 {\n    return a + b * c\n}\n",
            "fn f(a: I64, b: I64, c: I64) -> I64 {\n    return a + (b * c)\n}\n",
        ),
        (
            "bool_ops",
            "fn f(a: Bool, b: Bool) -> Bool {\n    return !a && b\n}\n",
            "fn f(a: Bool, b: Bool) -> Bool {\n    return (not a) and b\n}\n",
        ),
        (
            "semicolon",
            "fn f() -> I64 {\n    return 1;\n}\n",
            "fn f() -> I64 {\n    return 1\n}\n",
        ),
        (
            "multi_arg_named",
            "fn g(a: I64, b: I64) -> I64 {\n    return a + b\n}\nfn f() -> I64 {\n    return g(1, 2)\n}\n",
            "fn g(a: I64, b: I64) -> I64 {\n    return a + b\n}\nfn f() -> I64 {\n    return g(a: 1, b: 2)\n}\n",
        ),
    ];

    for (tag, bad, good) in pairs {
        let bf = dir.join(format!("{tag}_bad.x"));
        let gf = dir.join(format!("{tag}_good.x"));
        fs::write(&bf, bad).unwrap();
        fs::write(&gf, good).unwrap();

        let rb = Command::new(&x).arg("check").arg(&bf).output().unwrap();
        assert_ne!(rb.status.code(), Some(0), "{tag} 左边写法应编译不过");

        let rg = Command::new(&x).arg("check").arg(&gf).output().unwrap();
        assert_eq!(
            rg.status.code(),
            Some(0),
            "{tag} 右边写法应通过:\n{}",
            String::from_utf8_lossy(&rg.stdout)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

// --- T4 D7: 测试文件里写了 tool 的假线 ---

#[test]
fn t4_d7_fake_strand_with_tools_in_test_file() {
    let dir = temp_dir("d7");
    let x = x_bin();

    fs::write(dir.join("x.pack"), "pack d7demo @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"/// 正式线。
strand Real @1 {
    /// 正式工具。
    tool ping() -> I64 {
        return 1
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("fake_test.x"),
        r#"use std.testing

/// 测试文件里带工具的假线。
strand FakeWithTool @1 {
    var count: I64 = 0

    /// 带范围检查的工具。
    tool add(n: I64 in 1..=10) -> I64 {
        set count = count + n
        return count
    }

    /// 带 uses fire 的工具。
    tool fire_inc() -> I64 uses fire {
        set count = count + 100
        return count
    }
}

test "D7 fake strand tool calls, range checks, fire, and call_json" {
    const h = weave FakeWithTool
    expect h.add(n: 3) == 3
    expect testing.call_json(h: h, name: "add", args: "{\"n\":4}") == ok("7")
    // 越界参数应报 bad_args
    const bad = testing.call_json(h: h, name: "add", args: "{\"n\":99}")
    expect match bad {
        err(bad_args(_)) => true
        _ => false
    }
    const f = fire h.fire_inc()
        compensate none
    expect f == 107
}
"#,
    )
    .unwrap();

    // 1. x test 通过，且 --update 不给测试文件里的假线写快照
    let r = Command::new(&x)
        .args(["test", "--update"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "D7 x test --update 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    // 确认快照目录/文件里没有 FakeWithTool
    for ent in fs::read_dir(&dir).unwrap().flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        assert!(
            !name.contains("FakeWithTool"),
            "--update 不应给假线写快照: {name}"
        );
    }

    // 2. x build 和 x tools 输出里都不包含 FakeWithTool
    let out_dir = dir.join("build_out");
    let rb = Command::new(&x)
        .args(["build", "--json"])
        .arg(&dir)
        .arg("--out")
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(rb.status.code(), Some(0));
    let b_out = String::from_utf8_lossy(&rb.stdout);
    assert!(b_out.contains("Real") && !b_out.contains("FakeWithTool"));

    let rt = Command::new(&x).arg("tools").arg(&dir).output().unwrap();
    assert_eq!(rt.status.code(), Some(0));
    let t_out = String::from_utf8_lossy(&rt.stdout);
    assert!(t_out.contains("Real") && !t_out.contains("FakeWithTool"));

    let _ = fs::remove_dir_all(&dir);
}
