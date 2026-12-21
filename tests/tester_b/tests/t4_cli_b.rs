//! T4 D2 跨平台测试：x test 命令行选项、-k 过滤、--json 输出、错误退出码 2 与工具说明快照。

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
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_t4_cli_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn t4_d2_x_test_cli_filter_json_and_snapshots() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("cli_snap");
    fs::write(dir.join("x.pack"), "pack snap_demo @1.0.0\n").unwrap();
    let lib_path = dir.join("svc.x");
    fs::write(
        &lib_path,
        r#"/// 带工具的线。
strand Svc @1 {
    /// 问候工具。
    /// name: 名字
    tool greet(name: String) -> String {
        return name
    }
}

/// 无工具线（不应写快照）。
strand NoTool @1 {
    weave {
        log("hi")
    }
}
"#,
    )
    .unwrap();
    let test_path = dir.join("svc_test.x");
    fs::write(
        &test_path,
        r#"/// 测试文件里的线（不应写快照）。
strand InTest @1 {
    /// 测试线工具。
    tool noop() -> I64 {
        return 0
    }
}

test "包含\"引号\"和\\反斜杠的测试" {
    expect 1 == 1
}

test "alpha 过滤测试" {
    expect 2 == 2
}
"#,
    )
    .unwrap();

    // 1. 不给路径时测试当前目录；给测试文件时测试它所在目录
    let r_cwd = Command::new(&x).arg("test").current_dir(&dir).output().unwrap();
    assert_eq!(r_cwd.status.code(), Some(0), "当前目录 x test 应成功:\n{}", String::from_utf8_lossy(&r_cwd.stderr));

    let r_file = Command::new(&x).args(["test"]).arg(&test_path).output().unwrap();
    assert_eq!(r_file.status.code(), Some(0));

    // 2. -k 过滤只列出匹配的测试
    let r_k = Command::new(&x).args(["test", "-k", "alpha"]).arg(&dir).output().unwrap();
    let out_k = String::from_utf8_lossy(&r_k.stdout);
    assert_eq!(r_k.status.code(), Some(0));
    assert!(out_k.contains("alpha") && !out_k.contains("引号"), "-k 过滤输出:\n{out_k}");

    // 3. 错误选项 / 缺 -k 参数 / 非正 --timeout -> 退出码 2
    assert_eq!(Command::new(&x).args(["test", "--unknown-flag"]).arg(&dir).output().unwrap().status.code(), Some(2));
    assert_eq!(Command::new(&x).args(["test", "-k"]).output().unwrap().status.code(), Some(2));
    assert_eq!(Command::new(&x).args(["test", "--timeout", "0"]).arg(&dir).output().unwrap().status.code(), Some(2));

    // 4. --json 每行合法 JSON，末行 summary，引号与反斜杠正确转义
    let r_json = Command::new(&x).args(["test", "--json"]).arg(&dir).output().unwrap();
    assert_eq!(r_json.status.code(), Some(0));
    let jout = String::from_utf8_lossy(&r_json.stdout);
    let lines: Vec<&str> = jout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(lines.len() >= 3, "应至少有 2 条测试 + 1 条 summary:\n{jout}");
    assert!(lines.last().unwrap().contains("\"summary\""), "末行应含 summary:\n{jout}");
    assert!(jout.contains("\\\"引号\\\"") && jout.contains("\\\\反斜杠"), "引号和反斜杠应转义:\n{jout}");

    // 5. 快照 --update：只给有工具的非测试线写 _snapshots/Svc.tools.json
    let r_upd = Command::new(&x).args(["test", "--update"]).arg(&dir).output().unwrap();
    assert_eq!(r_upd.status.code(), Some(0), "--update 应成功:\n{}", String::from_utf8_lossy(&r_upd.stderr));
    let snap_dir = dir.join("_snapshots");
    let svc_snap = snap_dir.join("Svc.tools.json");
    assert!(svc_snap.exists(), "应生成 Svc.tools.json");
    assert!(!snap_dir.join("NoTool.tools.json").exists(), "无工具线不应写快照");
    assert!(!snap_dir.join("InTest.tools.json").exists(), "测试文件里的线不应写快照");

    // CRLF 换行下快照内容相同应通过
    let snap_content = fs::read_to_string(&svc_snap).unwrap();
    fs::write(&svc_snap, snap_content.replace('\n', "\r\n")).unwrap();
    let r_crlf = Command::new(&x).arg("test").arg(&dir).output().unwrap();
    assert_eq!(r_crlf.status.code(), Some(0), "CRLF 快照应视为一致");

    // 改了工具文档后报 SNAP 差异，退出码 1，--json 输出 status=differ 与 diff 数组
    let modified = fs::read_to_string(&lib_path).unwrap().replace("问候工具。", "修改后的问候工具。");
    fs::write(&lib_path, modified).unwrap();
    let r_diff = Command::new(&x).arg("test").arg(&dir).output().unwrap();
    let diff_out = String::from_utf8_lossy(&r_diff.stdout);
    assert_eq!(r_diff.status.code(), Some(1), "快照变更应退出 1:\n{diff_out}");
    assert!(diff_out.contains("SNAP") && diff_out.contains('-') && diff_out.contains('+'), "应列出 SNAP 与 -/+ 差异:\n{diff_out}");

    let r_diff_json = Command::new(&x).args(["test", "--json"]).arg(&dir).output().unwrap();
    let diff_jout = String::from_utf8_lossy(&r_diff_json.stdout);
    assert_eq!(r_diff_json.status.code(), Some(1));
    assert!(
        diff_jout.contains("\"snapshot\"") && diff_jout.contains("\"differ\"") && diff_jout.contains("\"diff\""),
        "--json 快照差异格式不符:\n{diff_jout}"
    );

    // 6. 有检查错误时退出码 2
    fs::write(&lib_path, "this is broken syntax ???\n").unwrap();
    let r_err = Command::new(&x).arg("test").arg(&dir).output().unwrap();
    assert_eq!(r_err.status.code(), Some(2), "检查错误应退出码 2");

    let _ = fs::remove_dir_all(&dir);
}
