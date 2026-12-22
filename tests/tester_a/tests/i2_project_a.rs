//! I2 测试：改自己的项目 std.project、x build --json 与 x test --json（PJ1–PJ6）。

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
    let p = std::env::temp_dir().join(format!("x_tester_a_pj_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- PJ1, PJ2, PJ3, PJ4: self_update 示例、接口检查、假线、辅助函数与工具 Schema ---

#[test]
fn i2_pj1_to_pj4_std_project_example_checks_helpers_and_tools() {
    let x = x_bin();

    // 1. 规范示例 spec/examples/self_update 的 3 个测试全部通过
    let self_upd = workspace_root()
        .join("spec")
        .join("examples")
        .join("self_update");
    let r = Command::new(&x).arg("test").arg(&self_upd).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "self_update x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    // 2. PJ1: 单文件 need project.Project@1 能检查和降级；write 不写 fire / 缺 uses fire / lambda / 未处理结果报错
    let dir = temp_dir("pj1");
    let ok_single = dir.join("single.x");
    fs::write(
        &ok_single,
        r#"use std.project

/// 使用 Project 的单文件线。
strand Single @1 {
    need app: project.Project@1 optional

    /// 写文件必须用 fire 与 uses fire。
    tool touch() -> Bool uses fire {
        return true
    }
}
"#,
    )
    .unwrap();
    let r = Command::new(&x).arg("check").arg(&ok_single).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "单文件 need Project 应通过:\n{}",
        String::from_utf8_lossy(&r.stdout)
    );

    // 错误检查：write 不写 fire (X0411)、缺 uses fire (X0441)、未处理 Result (X0353)
    let bad_single = dir.join("bad_single.x");
    fs::write(
        &bad_single,
        r#"use std.project

/// 错误测试线。
strand Bad @1 {
    need app: project.Project@1

    /// 不写 fire 报 X0411，未处理结果报 X0353。
    tool bad() -> Unit {
        app.write(changes: [])
    }

    /// 写了 fire 但签名缺 uses fire 报 X0441。
    tool bad_uses() -> Unit {
        const r = fire app.write(changes: [])
            compensate none
        match r {
            ok(_) => log("ok")
            err(_) => log("err")
        }
    }
}
"#,
    )
    .unwrap();
    let r = Command::new(&x)
        .args(["check", "--json"])
        .arg(&bad_single)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(out.contains("X0411"), "write 不写 fire 应报 X0411:\n{out}");
    assert!(out.contains("X0441"), "缺 uses fire 应报 X0441:\n{out}");
    assert!(out.contains("X0353"), "未处理 Result 应报 X0353:\n{out}");

    // 3. PJ3 & PJ4: 辅助函数（Change.create/edit/remove、has_errors、Problem.text、Tested.is_ok、Built.image）与 x tools schema
    let pkg = dir.join("pj34");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack pj34 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("lib.x"),
        r#"use std.project

/// 工具参数/结果使用全部 project 类型。
strand Inspector @1 {
    /// 回显 Entry。
    tool echo_entry(e: project.Entry) -> project.Entry {
        return e
    }
    /// 回显 Source。
    tool echo_source(s: project.Source) -> project.Source {
        return s
    }
    /// 回显 Problem。
    tool echo_problem(p: project.Problem) -> project.Problem {
        return p
    }
    /// 回显 Tested。
    tool echo_tested(t: project.Tested) -> project.Tested {
        return t
    }
    /// 回显 Built。
    tool echo_built(b: project.Built) -> project.Built {
        return b
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("lib_test.x"),
        r#"use std.project

test "PJ3 helpers: Change, has_errors, Problem.text, Tested.is_ok, Built.image" {
    const c1 = project.Change.create(path: "a.x", text: "fn f() {}")
    expect c1.text == some("fn f() {}")
    expect c1.base == none

    const src1 = project.Source { text: "old", rev: "h1" }
    const src2 = project.Source { text: "old2", rev: "h2" }
    const c2 = project.Change.edit(path: "a.x", old: src1, text: "fn g() {}")
    expect c2.text == some("fn g() {}")
    expect c2.base == some("h1")

    const c3 = project.Change.remove(path: "a.x", old: src2)
    expect c3.text == none
    expect c3.base == some("h2")

    const warn_p = project.Problem {
        file: "a.x", line: 1, col: 2, code: "X0162", warning: true,
        message: "unused", hint: none, fix: none,
    }
    const err_p = project.Problem {
        file: "a.x", line: 3, col: 4, code: "X0102", warning: false,
        message: "need set", hint: some("add set"), fix: none,
    }
    expect not project.has_errors(problems: [])
    expect not project.has_errors(problems: [warn_p])
    expect project.has_errors(problems: [warn_p, err_p])
    expect err_p.text().contains("X0102") and err_p.text().contains("add set")
    expect warn_p.text().contains("X0162")

    const t_ok = project.Tested { problems: [warn_p], passed: 2, failures: [] }
    expect t_ok.is_ok()
    const t_err = project.Tested { problems: [err_p], passed: 0, failures: [] }
    expect not t_err.is_ok()

    const built = project.Built {
        problems: [],
        images: [project.Image { name: "app.Worker", path: "app.Worker.xs" }],
    }
    expect built.image(name: "app.Worker") == some("app.Worker.xs")
    expect built.image(name: "missing") == none
}
"#,
    )
    .unwrap();

    let r = Command::new(&x).arg("test").arg(&pkg).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "PJ3 x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    // PJ4: x tools 生成有效 JSON Schema
    let t_out = Command::new(&x).arg("tools").arg(&pkg).output().unwrap();
    assert_eq!(t_out.status.code(), Some(0));
    let schema: Value = serde_json::from_slice(&t_out.stdout).expect("x tools 输出应为合法 JSON");
    let txt = schema.to_string();
    assert!(txt.contains("echo_entry") && txt.contains("echo_built"));

    let _ = fs::remove_dir_all(&dir);
}

// --- PJ5 & PJ6: x build --json 与 x test --json ---

#[test]
fn i2_pj5_pj6_build_and_test_json_outputs() {
    let x = x_bin();
    let dir = temp_dir("pj56");

    // 1. PJ5: 无错误时每根线一行 image/path/tools（无工具线 tools 为 null）
    let ok_pkg = dir.join("ok_pkg");
    fs::create_dir_all(&ok_pkg).unwrap();
    fs::write(ok_pkg.join("x.pack"), "pack pj5ok @1.0.0\n").unwrap();
    fs::write(
        ok_pkg.join("main.x"),
        r#"/// 有工具线。
strand WithTool @1 {
    /// 工具。
    tool ping() -> I64 {
        return 1
    }
}
/// 无工具线。
strand NoTool @1 {
    weave {
        log("hi")
    }
}
"#,
    )
    .unwrap();
    let out_dir = dir.join("out_ok");
    let r = Command::new(&x)
        .args(["build", "--json"])
        .arg(&ok_pkg)
        .arg("--out")
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    let lines: Vec<Value> = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("每行都必须是合法 JSON"))
        .collect();
    assert_eq!(lines.len(), 2, "两根线应输出恰好 2 行 JSON: {lines:?}");
    let with_tool = lines.iter().find(|v| v["image"] == "pj5ok.WithTool").unwrap();
    let no_tool = lines.iter().find(|v| v["image"] == "pj5ok.NoTool").unwrap();
    assert!(with_tool["tools"].is_string());
    assert!(no_tool["tools"].is_null());

    // 2. PJ5: 有错误时每条诊断一行，退出码 1；PJ6: x test --json 检查有错时诊断写 stdout，退出码 2
    let bad_pkg = dir.join("bad_pkg");
    fs::create_dir_all(&bad_pkg).unwrap();
    fs::write(bad_pkg.join("x.pack"), "pack pj5bad @1.0.0\n").unwrap();
    fs::write(
        bad_pkg.join("main.x"),
        "fn broken() -> I64 {\n    return \"not_int\"\n}\n",
    )
    .unwrap();
    let rb = Command::new(&x)
        .args(["build", "--json"])
        .arg(&bad_pkg)
        .arg("--out")
        .arg(dir.join("out_bad"))
        .output()
        .unwrap();
    assert_eq!(rb.status.code(), Some(1));
    let b_lines: Vec<Value> = String::from_utf8_lossy(&rb.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("诊断行必须是合法 JSON"))
        .collect();
    assert!(b_lines.iter().any(|v| v["code"] == "X0320"));

    let rt = Command::new(&x)
        .args(["test", "--json"])
        .arg(&bad_pkg)
        .output()
        .unwrap();
    assert_eq!(rt.status.code(), Some(2), "x test --json 检查错误应退出 2");
    let t_lines: Vec<Value> = String::from_utf8_lossy(&rt.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("x test --json 诊断行必须是合法 JSON"))
        .collect();
    assert!(t_lines.iter().any(|v| v["code"] == "X0320"));

    // 3. PJ6: 失败用例的 JSON 行包含 text，且含中文与引号转义合法
    let fail_test_pkg = dir.join("fail_test");
    fs::create_dir_all(&fail_test_pkg).unwrap();
    fs::write(fail_test_pkg.join("x.pack"), "pack pj6fail @1.0.0\n").unwrap();
    fs::write(
        fail_test_pkg.join("a_test.x"),
        "test \"中文失败 \\\"引号\\\"\" {\n    expect 1 == 2\n}\n",
    )
    .unwrap();
    let rf = Command::new(&x)
        .args(["test", "--json"])
        .arg(&fail_test_pkg)
        .output()
        .unwrap();
    assert_eq!(rf.status.code(), Some(1));
    let f_lines: Vec<Value> = String::from_utf8_lossy(&rf.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("每行都应为合法 JSON"))
        .collect();
    let failed_row = f_lines
        .iter()
        .find(|v| v["status"] == "fail")
        .expect("应有 status=fail 的行");
    assert!(
        failed_row["text"].as_str().is_some_and(|s| !s.is_empty()),
        "失败行应包含非空 text: {failed_row}"
    );

    let _ = fs::remove_dir_all(&dir);
}
