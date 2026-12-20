//! M5 A5–A7 测试：限制写进 Schema（跨平台）、入口限制运行时检查与 x build 产物 .tools.json（Windows）。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn bin_path(name: &str) -> PathBuf {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_m5_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- A5: 各种限制写进 Schema ---

#[test]
fn m5_a5_refinements_in_json_schema() {
    let x = bin_path("x");
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("a5_schema");
    let file = dir.join("ref_mod.x");
    let src = r#"record Payload {
    tag: String len 2..=8
}

/// 限制 Schema 测试线。
strand RefS @1 {
    /// 带各类限制的工具。
    tool check_all(
        inc: I64 in -10..=1_000,
        exc: I64 in 0x10..0x20,
        clamped: U8 in -5..=500,
        flt: F64 in 0.5..2.5,
        txt: String len 1..10,
        xs: List[I64] len 1..=4,
        raw: Bytes len 2..=16,
        pay_rec: Payload,
    ) {
        log("\{inc},\{exc},\{clamped},\{flt},\{txt},\{xs.len()},\{raw.len()},\{pay_rec.tag}")
    }
}
"#;
    fs::write(&file, src).unwrap();

    let out = Command::new(&x).args(["tools"]).arg(&file).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "x tools 失败:\n{stderr}");

    // in -10..=1_000 -> minimum: -10, maximum: 1000
    assert!(stdout.contains("\"minimum\": -10") && stdout.contains("\"maximum\": 1000"), "{stdout}");
    // in 0x10..0x20 -> 16..=31
    assert!(stdout.contains("\"minimum\": 16") && stdout.contains("\"maximum\": 31"), "{stdout}");
    // U8 in -5..=500 与 U8 (0..=255) 取交集 -> 0..=255
    assert!(stdout.contains("\"minimum\": 0") && stdout.contains("\"maximum\": 255"), "{stdout}");
    // F64 in 0.5..2.5 -> exclusiveMaximum: 2.5
    assert!(stdout.contains("\"exclusiveMaximum\": 2.5"), "{stdout}");
    // String len 1..10 -> minLength: 1, maxLength: 9
    assert!(stdout.contains("\"minLength\": 1") && stdout.contains("\"maxLength\": 9"), "{stdout}");
    // List len 1..=4 -> minItems: 1, maxItems: 4
    assert!(stdout.contains("\"minItems\": 1") && stdout.contains("\"maxItems\": 4"), "{stdout}");
    // Bytes len 2..=16 -> x-minBytes / x-maxBytes
    assert!(stdout.contains("\"x-minBytes\": 2") && stdout.contains("\"x-maxBytes\": 16"), "{stdout}");
    // 记录字段限制 tag: String len 2..=8
    assert!(stdout.contains("\"minLength\": 2") && stdout.contains("\"maxLength\": 8"), "{stdout}");

    let _ = fs::remove_dir_all(&dir);
}

// --- A6 + A7: 入口限制检查（越界不改状态、Unicode 字符数、等待工具）与 .tools.json 产物 ---

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
#[test]
fn m5_a6_a7_entry_bounds_check_and_build_tools_json() {
    let x = bin_path("x");
    let xhost = bin_path("xhost");
    assert!(x.exists() && xhost.exists(), "请先构建 x 和 xhost");

    let dir = temp_dir("a6_a7");
    let file = dir.join("bounds.x");
    let src = r#"/// 有工具的限制测试线。
strand Guarded @1 {
    var count: I64 = 0

    /// 负数与开区间上限测试：-5..10（合法值 -5..=9）。
    tool add(n: I64 in -5..10) -> I64 {
        set count = count + n
        return count
    }

    /// 会等待的工具同样检查限制。
    tool wait_add(n: I64 in 1..=5) -> I64 {
        wait 5ms
        set count = count + n
        return count
    }

    /// 字符串长度按 Unicode 标量计（中文和 emoji 各算 1）。
    tool set_name(s: String len 1..=3) -> I64 {
        set count = count + 1
        return count
    }

    /// 读取当前计数（无限制）。
    tool get() -> I64 {
        return count
    }
}

/// 无工具线：不应生成 .tools.json。
strand NoTools @1 {
    weave {
        log("no_tools")
    }
}
"#;
    fs::write(&file, src).unwrap();

    // A7: 0.2 和 0.1 都生成 Guarded.tools.json，不生成 NoTools.tools.json
    for (tag, xir_ver) in [("v02", "0.2"), ("v01", "0.1")] {
        let out_dir = dir.join(format!("out_{tag}"));
        let mut cmd = Command::new(&x);
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let cargo_bin = PathBuf::from(profile).join(".cargo").join("bin");
            let cur = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{};{cur}", cargo_bin.display()));
        }
        let built = cmd
            .args(["build"])
            .arg(&file)
            .args(["--xir", xir_ver, "--out"])
            .arg(&out_dir)
            .output()
            .unwrap();
        assert_eq!(
            built.status.code(),
            Some(0),
            "build ({tag}) 失败:\n{}\n{}",
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );
        assert!(out_dir.join("bounds.Guarded.xs").exists());
        assert!(out_dir.join("bounds.Guarded.tools.json").exists(), "有工具的线应生成 .tools.json");
        assert!(out_dir.join("bounds.NoTools.xs").exists());
        assert!(
            !out_dir.join("bounds.NoTools.tools.json").exists(),
            "无工具的线不应生成 .tools.json"
        );
    }

    // A6: 在 0.2 镜像上用 xhost --call 和 --call-json 测边界
    let xs = dir.join("out_v02").join("bounds.Guarded.xs");

    // 1. 合法端点 -5、9、wait_add(5) 成功
    let ok_run = Command::new(&xhost)
        .arg(&xs)
        .args([
            "--call", "1.add=-5",
            "--call", "1.add=9",
            "--call", "1.wait_add=5",
            "--call", "1.get",
        ])
        .output()
        .unwrap();
    let ok_out = String::from_utf8_lossy(&ok_run.stdout);
    assert_eq!(ok_run.status.code(), Some(0), "合法边界应成功:\n{ok_out}");
    assert!(ok_out.contains("1.get = 9"), "(-5)+9+5 = 9:\n{ok_out}");

    // 2. 开区间上限 10 越界失败（通过 --call 绕过 JSON 校验直达入口检查），退出码 1
    let bad_hi = Command::new(&xhost)
        .arg(&xs)
        .args(["--call", "1.add=10"])
        .output()
        .unwrap();
    assert_eq!(bad_hi.status.code(), Some(1), "越界上限 10 应失败");
    let hi_both = format!(
        "{}{}",
        String::from_utf8_lossy(&bad_hi.stdout),
        String::from_utf8_lossy(&bad_hi.stderr)
    );
    assert!(hi_both.contains("n"), "失败原因应包含参数名 n:\n{hi_both}");

    // 3. String len 1..=3：中文 + emoji 共 3 个标量 ("中😀a") 应通过，4 个标量应拒绝
    let uni_ok = Command::new(&xhost)
        .arg(&xs)
        .args(["--call-json", "1.set_name={\"s\":\"中😀a\"}"])
        .output()
        .unwrap();
    assert_eq!(
        uni_ok.status.code(),
        Some(0),
        "3 个 Unicode 标量应通过:\n{}\n{}",
        String::from_utf8_lossy(&uni_ok.stdout),
        String::from_utf8_lossy(&uni_ok.stderr)
    );
    let uni_bad = Command::new(&xhost)
        .arg(&xs)
        .args(["--call-json", "1.set_name={\"s\":\"中😀ab\"}"])
        .output()
        .unwrap();
    assert_eq!(uni_bad.status.code(), Some(1), "4 个 Unicode 标量应拒绝");

    let _ = fs::remove_dir_all(&dir);
}
