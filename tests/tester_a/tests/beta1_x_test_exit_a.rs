//! beta 1: x test 没有运行的测试不算通过（tests/scope/beta1-x-test-exit-claude.md：BT1–BT7）。
#![cfg(target_arch = "x86_64")]

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Project, Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn bin_path(name: &str) -> PathBuf {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_bt_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn parse_json_lines(stdout: &str) -> Vec<Value> {
    stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("非法 JSON 行: {e}\n{l}")))
        .collect()
}

fn copy_only_x(dir: &Path) -> PathBuf {
    let solo = dir.join("solo_bin");
    fs::create_dir_all(&solo).unwrap();
    let dst = solo.join(format!("x{}", std::env::consts::EXE_SUFFIX));
    fs::copy(bin_path("x"), &dst).expect("copy x binary");
    dst
}

#[test]
fn beta1_bt1_to_bt6_x_test_exit_codes() {
    let dir = temp_dir("exit");
    let x_full = bin_path("x");
    let x_solo = copy_only_x(&dir);

    // 创建一个带工具和两个测试的包
    let pkg = dir.join("sample_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack btsample @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 示例线。
strand Calc @1 {
    /// 加一。
    /// n: 输入值
    tool inc(n: I64) -> I64 {
        return n + 1
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("main_test.x"),
        r#"test "alpha pass" {
    const c = weave Calc
    expect c.inc(1) == 2
}

test "beta pass" {
    const c = weave Calc
    expect c.inc(10) == 11
}
"#,
    )
    .unwrap();

    // --- BT1: 三个程序齐全，测试全部通过 -> 退出码 0，pass == total，skip == 0 ---
    let out1 = Command::new(&x_full)
        .args(["test", pkg.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let s1 = String::from_utf8_lossy(&out1.stdout);
    let e1 = String::from_utf8_lossy(&out1.stderr);
    assert_eq!(out1.status.code(), Some(0), "BT1 应退出 0:\nstdout={s1}\nstderr={e1}");
    let j1 = parse_json_lines(&s1);
    let sum1 = j1.last().unwrap();
    assert_eq!(sum1["summary"]["total"], 2);
    assert_eq!(sum1["summary"]["pass"], 2);
    assert_eq!(sum1["summary"]["skip"], 0);
    assert_eq!(sum1["summary"]["fail"], 0);

    // --- BT2: 只有 x（缺 xtest），带 --json 和不带 --json -> 退出码 1，每条 skip 写明缺 xtest，stderr 说明有几个未运行 ---
    let out2_json = Command::new(&x_solo)
        .args(["test", pkg.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let s2j = String::from_utf8_lossy(&out2_json.stdout);
    let e2j = String::from_utf8_lossy(&out2_json.stderr);
    assert_eq!(out2_json.status.code(), Some(1), "BT2 --json 缺 xtest 应退出 1:\nstdout={s2j}\nstderr={e2j}");
    let j2 = parse_json_lines(&s2j);
    let cases2: Vec<&Value> = j2.iter().filter(|v| v.get("test").is_some()).collect();
    assert_eq!(cases2.len(), 2);
    for c in cases2 {
        assert_eq!(c["status"], "skip", "BT2 每条应为 skip: {c}");
        let msg = c["message"].as_str().unwrap_or("");
        assert!(msg.contains("xtest"), "BT2 skip 信息应写明缺 xtest: {c}");
    }
    let sum2 = j2.last().unwrap();
    assert_eq!(sum2["summary"]["total"], 2);
    assert_eq!(sum2["summary"]["skip"], 2);
    assert_eq!(sum2["summary"]["pass"], 0);
    assert!(
        e2j.contains("2") && e2j.contains("did not run"),
        "BT2 --json stderr 应说明有几个没有运行: {e2j}"
    );

    let out2_plain = Command::new(&x_solo)
        .args(["test", pkg.to_str().unwrap()])
        .output()
        .unwrap();
    let s2p = String::from_utf8_lossy(&out2_plain.stdout);
    let e2p = String::from_utf8_lossy(&out2_plain.stderr);
    assert_eq!(out2_plain.status.code(), Some(1), "BT2 纯文本缺 xtest 应退出 1:\nstdout={s2p}\nstderr={e2p}");
    assert!(s2p.contains("xtest") || e2p.contains("xtest"), "BT2 纯文本应提到 xtest:\nstdout={s2p}\nstderr={e2p}");
    assert!(
        e2p.contains("2") && e2p.contains("did not run"),
        "BT2 纯文本 stderr 应说明有几个没有运行: {e2p}"
    );

    // --- BT3: -k 写不存在的文字 -> 退出码 0，total == 0，stderr 说明没有选中，--json stdout 每行仍是 JSON ---
    let out3 = Command::new(&x_full)
        .args(["test", pkg.to_str().unwrap(), "-k", "no_such_case_xyz", "--json"])
        .output()
        .unwrap();
    let s3 = String::from_utf8_lossy(&out3.stdout);
    let e3 = String::from_utf8_lossy(&out3.stderr);
    assert_eq!(out3.status.code(), Some(0), "BT3 应退出 0:\nstdout={s3}\nstderr={e3}");
    let j3 = parse_json_lines(&s3);
    assert_eq!(j3.last().unwrap()["summary"]["total"], 0);
    assert!(!e3.trim().is_empty(), "BT3 stderr 应说明没有选中任何测试");

    // --- BT4: 没有测试的包，不带 -k -> 退出码 0，不出现 BT3 的说明 ---
    let empty_pkg = dir.join("no_tests_pkg");
    fs::create_dir_all(&empty_pkg).unwrap();
    fs::write(empty_pkg.join("x.pack"), "pack notests @1.0.0\n").unwrap();
    fs::write(empty_pkg.join("lib.x"), "/// 返回一。\npub fn one() -> I64 {\n    return 1\n}\n").unwrap();
    let out4 = Command::new(&x_full)
        .args(["test", empty_pkg.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let s4 = String::from_utf8_lossy(&out4.stdout);
    let e4 = String::from_utf8_lossy(&out4.stderr);
    assert_eq!(out4.status.code(), Some(0), "BT4 应退出 0:\nstdout={s4}\nstderr={e4}");
    let j4 = parse_json_lines(&s4);
    assert_eq!(j4.last().unwrap()["summary"]["total"], 0);
    assert!(
        e4.trim().is_empty() || e4 != e3,
        "BT4 不带 -k 不应出现 BT3 的未选中说明: e4={e4:?}, e3={e3:?}"
    );

    // --- BT5: 只有快照不同 -> 退出码 1；失败 + 跳过 -> 退出码 1 ---
    // 先生成快照，再改文档使快照不同
    let upd = Command::new(&x_full)
        .args(["test", pkg.to_str().unwrap(), "--update"])
        .output()
        .unwrap();
    assert_eq!(upd.status.code(), Some(0), "BT5 --update 应成功");
    fs::write(
        pkg.join("main.x"),
        r#"/// 示例线（已改文档）。
strand Calc @1 {
    /// 加一（文档变了）。
    /// n: 输入值
    tool inc(n: I64) -> I64 {
        return n + 1
    }
}
"#,
    )
    .unwrap();
    let out5_snap = Command::new(&x_full)
        .args(["test", pkg.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let s5s = String::from_utf8_lossy(&out5_snap.stdout);
    assert_eq!(out5_snap.status.code(), Some(1), "BT5 仅快照不同应退出 1:\nstdout={s5s}");
    let j5s = parse_json_lines(&s5s);
    assert_eq!(j5s.last().unwrap()["summary"]["pass"], 2);
    assert_eq!(j5s.last().unwrap()["summary"]["fail"], 0);
    assert_eq!(j5s.last().unwrap()["summary"]["snapshots"], 1);

    // 失败 + 跳过（一个包内含坏断言，用缺 xtest 的 x_solo 跑则全部 skip，或快照不同 + 缺 xtest）
    let out5_both = Command::new(&x_solo)
        .args(["test", pkg.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert_eq!(out5_both.status.code(), Some(1), "BT5 快照不同+跳过应退出 1");

    // --- BT6: 参数错误、检查错误 -> 退出码 2 ---
    let out6_arg = Command::new(&x_full)
        .args(["test", "--unknown-flag-xyz"])
        .output()
        .unwrap();
    assert_eq!(out6_arg.status.code(), Some(2), "BT6 参数错误应退出 2");

    let bad_pkg = dir.join("bad_check_pkg");
    fs::create_dir_all(&bad_pkg).unwrap();
    fs::write(bad_pkg.join("x.pack"), "pack badchk @1.0.0\n").unwrap();
    fs::write(bad_pkg.join("bad_test.x"), "test \"bad\" {\n    const x: I64 = \"oops\"\n    expect x == 1\n}\n").unwrap();
    let out6_chk = Command::new(&x_full)
        .args(["test", bad_pkg.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert_eq!(out6_chk.status.code(), Some(2), "BT6 检查错误应退出 2");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn beta1_bt7_std_project_missing_xtest_reports_reason() {
    let dir = temp_dir("bt7");
    let x_full = bin_path("x");
    let x_solo = copy_only_x(&dir);

    // 代理线：调用 std.project.run_tests()
    let proxy_pkg = dir.join("proxy_pkg");
    fs::create_dir_all(&proxy_pkg).unwrap();
    fs::write(proxy_pkg.join("x.pack"), "pack bt7proxy @1.0.0\n").unwrap();
    fs::write(
        proxy_pkg.join("main.x"),
        r#"use std.project

/// 代理测试。
strand Proxy @1 {
    need app: project.Project@1

    /// 运行项目测试。
    tool run_it() -> Result[project.Tested, project.ProjectErr] {
        return app.run_tests()
    }
}
"#,
    )
    .unwrap();
    let proxy_out = dir.join("proxy_out");
    let b = Command::new(&x_full)
        .args(["build", proxy_pkg.to_str().unwrap(), "--out", proxy_out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(b.status.code(), Some(0));

    // 被测项目
    let proj = dir.join("proj");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("x.pack"), "pack bt7proj @1.0.0\n").unwrap();
    fs::write(
        proj.join("app_test.x"),
        "test \"one\" {\n    expect 1 + 1 == 2\n}\n",
    )
    .unwrap();

    // 放行 Project，但工具指向缺少 xtest 的 solo x
    let mut rt = Runtime::new().unwrap();
    rt.allow_project("bt7proxy.Proxy", "app", Project::new(&proj).tool(&x_solo))
        .unwrap();
    let id = rt.weave(&proxy_out.join("bt7proxy.Proxy.xs")).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));
    let tools = Tools::bind(&rt, id).unwrap();
    let resp = tools.call("run_it", "{}", Some(Duration::from_secs(30))).unwrap();
    let val = match resp {
        Response::Value(v) => v,
        Response::Draft(_) => panic!("unexpected draft"),
    };
    // BT7: 缺 xtest 时仍报为失败（failures 非空，passed == 0，包含缺 xtest 原因且不能变成“x 没有说明原因”）
    let text = val.to_string();
    let ok_v = val.get("ok").unwrap_or_else(|| panic!("BT7 应返回 Tested 结果: {text}"));
    let passed = ok_v["passed"].as_i64().unwrap_or(-1);
    let failures = ok_v["failures"].as_array().expect("failures array");
    assert_eq!(passed, 0, "BT7 passed 应为 0: {text}");
    assert_eq!(failures.len(), 1, "BT7 应有 1 条失败记录: {text}");
    let fail_text = failures[0]["text"].as_str().unwrap_or("");
    assert!(
        fail_text.contains("xtest") && !fail_text.contains("did not say why") && !fail_text.contains("没有说明原因"),
        "BT7 失败原因应说明缺 xtest 且不含无原因兜底: {text}"
    );

    drop(tools);
    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}
