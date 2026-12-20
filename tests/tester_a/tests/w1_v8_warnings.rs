//! W1 V8 警告一级测试：x check 退出码与汇总、人读格式、--json severity、x lower/x build、x cases expect: warning。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn x_bin() -> PathBuf {
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir.join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_w1v8_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

const WARN_ONLY_SRC: &str = r#"/// 服务接口。
interface Svc @1 {
    fn work(x: I64) -> I64
}

/// 带陈旧读写的线。
strand Stale @1 {
    need svc: Svc@1
    var count: I64 = 0

    /// 触发 X0460 警告。
    tool run() -> I64 {
        const old = count
        const delta = svc.work(old)
        set count = old + delta
        return count
    }
}
"#;

const WARN_AND_ERR_SRC: &str = r#"/// 服务接口。
interface Svc @1 {
    fn work(x: I64) -> I64
}

/// 同时含警告与错误的线。
strand StaleErr @1 {
    need svc: Svc@1
    var count: I64 = 0

    /// 同时触发 X0460 警告和 X0320 错误。
    tool run() -> I64 {
        const old = count
        const delta = svc.work(old)
        set count = old + delta
        const bad: I64 = "oops"
        return count + bad
    }
}
"#;

#[test]
fn v8_check_human_json_exit_codes_and_lower_with_warning() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("check_json");

    // 1. 只有警告：退出码 0，人读含 "警告 X0460:" 和 "没有错误，有 1 个警告"
    let f_warn = dir.join("warn_only.x");
    fs::write(&f_warn, WARN_ONLY_SRC).unwrap();
    let out_w = Command::new(&x).args(["check"]).arg(&f_warn).output().unwrap();
    let text_w = format!(
        "{}{}",
        String::from_utf8_lossy(&out_w.stdout),
        String::from_utf8_lossy(&out_w.stderr)
    );
    assert_eq!(out_w.status.code(), Some(0), "只有警告时退出码应为 0:\n{text_w}");
    assert!(text_w.contains("警告 X0460:"), "人读格式应含 警告 X0460::\n{text_w}");
    assert!(
        text_w.contains("没有错误，有 1 个警告"),
        "汇总应写 没有错误，有 1 个警告:\n{text_w}"
    );

    // --json 含 "severity":"warning"
    let out_wj = Command::new(&x)
        .args(["check"])
        .arg(&f_warn)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(out_wj.status.code(), Some(0));
    let json_w = String::from_utf8_lossy(&out_wj.stdout);
    assert!(
        json_w.contains("\"code\":\"X0460\"") && json_w.contains("\"severity\":\"warning\""),
        "JSON 应包含 severity=warning:\n{json_w}"
    );

    // 2. 同时有错误和警告：退出码 1，汇总写 "共 1 个错误、1 个警告"，JSON 有两种 severity
    let f_both = dir.join("warn_and_err.x");
    fs::write(&f_both, WARN_AND_ERR_SRC).unwrap();
    let out_b = Command::new(&x).args(["check"]).arg(&f_both).output().unwrap();
    let text_b = format!(
        "{}{}",
        String::from_utf8_lossy(&out_b.stdout),
        String::from_utf8_lossy(&out_b.stderr)
    );
    assert_eq!(out_b.status.code(), Some(1), "有错误时退出码应为 1:\n{text_b}");
    assert!(
        text_b.contains("共 1 个错误、1 个警告"),
        "汇总应写 共 1 个错误、1 个警告:\n{text_b}"
    );

    let out_bj = Command::new(&x)
        .args(["check"])
        .arg(&f_both)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(out_bj.status.code(), Some(1));
    let json_b = String::from_utf8_lossy(&out_bj.stdout);
    assert!(
        json_b.contains("\"severity\":\"warning\"") && json_b.contains("\"severity\":\"error\""),
        "JSON 应同时含 warning 和 error severity:\n{json_b}"
    );

    // 3. 只有警告时 x lower 照常生成单元（退出码 0）
    let out_dir = dir.join("lower_out");
    let out_l = Command::new(&x)
        .args(["lower"])
        .arg(&f_warn)
        .args(["--out"])
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(out_l.status.code(), Some(0), "只有警告时 x lower 应成功");
    assert!(out_dir.join("warn_only.Stale.xir").exists());

    // 4. Windows 下只有警告时 x build 也照常生成 .xs
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    {
        let build_out = dir.join("build_out");
        let mut cmd = Command::new(&x);
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let cargo_bin = PathBuf::from(profile).join(".cargo").join("bin");
            let cur = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{};{cur}", cargo_bin.display()));
        }
        let out_bld = cmd
            .args(["build"])
            .arg(&f_warn)
            .args(["--out"])
            .arg(&build_out)
            .output()
            .unwrap();
        assert_eq!(
            out_bld.status.code(),
            Some(0),
            "只有警告时 x build 应成功:\n{}\n{}",
            String::from_utf8_lossy(&out_bld.stdout),
            String::from_utf8_lossy(&out_bld.stderr)
        );
        assert!(build_out.join("warn_only.Stale.xs").exists());
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v8_cases_expect_warning_header_validation_and_ok_rejects_warning() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("cases_warn");

    // 1. expect: warning X0460 @ 18 -> PASS
    let ok_warn = dir.join("001-ok-warn.x");
    fs::write(
        &ok_warn,
        format!("// case: 正常期望警告\n// stage: types\n// expect: warning X0460 @ 18\n{WARN_ONLY_SRC}"),
    )
    .unwrap();
    let p1 = Command::new(&x).args(["cases"]).arg(&ok_warn).output().unwrap();
    assert_eq!(
        p1.status.code(),
        Some(0),
        "expect: warning 应通过:\n{}",
        String::from_utf8_lossy(&p1.stdout)
    );

    // 2. 警告码写成 expect: error X0460 -> FAIL（用例头格式错误）
    let bad_hdr1 = dir.join("002-warn-as-error.x");
    fs::write(
        &bad_hdr1,
        format!("// case: 警告码写成 error\n// stage: types\n// expect: error X0460\n{WARN_ONLY_SRC}"),
    )
    .unwrap();
    let p2 = Command::new(&x).args(["cases"]).arg(&bad_hdr1).output().unwrap();
    assert_eq!(p2.status.code(), Some(1), "警告码写成 error 应判 FAIL");

    // 3. 错误码写成 expect: warning X0320 -> FAIL（用例头格式错误）
    let bad_hdr2 = dir.join("003-error-as-warn.x");
    fs::write(
        &bad_hdr2,
        "// case: 错误码写成 warning\n// stage: types\n// expect: warning X0320\nfn f() {\n    const x: I64 = \"a\"\n}\n",
    )
    .unwrap();
    let p3 = Command::new(&x).args(["cases"]).arg(&bad_hdr2).output().unwrap();
    assert_eq!(p3.status.code(), Some(1), "错误码写成 warning 应判 FAIL");

    // 4. expect: ok 出现警告算失败
    let ok_fails = dir.join("004-ok-with-warn.x");
    fs::write(
        &ok_fails,
        format!("// case: expect ok 出现警告应失败\n// stage: types\n// expect: ok\n{WARN_ONLY_SRC}"),
    )
    .unwrap();
    let p4 = Command::new(&x).args(["cases"]).arg(&ok_fails).output().unwrap();
    assert_eq!(p4.status.code(), Some(1), "expect: ok 出现警告应判 FAIL");

    let _ = fs::remove_dir_all(&dir);
}
