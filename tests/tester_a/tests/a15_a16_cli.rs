//! A15 文件格式 + A16 诊断输出与 CLI 行为。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn x_bin() -> PathBuf {
    // 优先使用 CARGO_TARGET_DIR，否则回退到 <仓库>/target/debug/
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
    let p = std::env::temp_dir().join(format!("x_tester_a_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- A15: 文件格式 ---

#[test]
fn a15_crlf_line_endings() {
    let src = "fn f() -> I64 {\r\n    const a = 1\r\n    return a\r\n}\r\n";
    let parsed = x_syntax::parse_source(src);
    assert!(parsed.diags.is_empty(), "CRLF 应正常解析: {:?}", parsed.diags);
}

#[test]
fn a15_utf8_bom() {
    let src = "\u{feff}fn f() {\n    const a = 1\n}\n";
    let parsed = x_syntax::parse_source(src);
    assert!(parsed.diags.is_empty(), "UTF-8 BOM 应正常解析: {:?}", parsed.diags);
}

#[test]
fn a15_no_trailing_newline() {
    let src = "fn f() {\n    const a = 1\n}";
    let parsed = x_syntax::parse_source(src);
    assert!(parsed.diags.is_empty(), "文件末尾没有换行应正常解析: {:?}", parsed.diags);
}

#[test]
fn a15_empty_file() {
    let parsed = x_syntax::parse_source("");
    assert!(parsed.diags.is_empty(), "空文件应正常解析: {:?}", parsed.diags);
}

#[test]
fn a15_comment_only_file() {
    let src = "// 只有注释\n// 第二行注释\n";
    let parsed = x_syntax::parse_source(src);
    assert!(parsed.diags.is_empty(), "只有注释的文件应正常解析: {:?}", parsed.diags);
}

#[test]
fn a15_non_utf8_file_cli_returns_error_not_crash() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("non_utf8");
    let file = dir.join("bad.x");
    fs::write(&file, [0xff, 0xfe, 0x00, 0x80]).unwrap();

    let out = Command::new(&bin).args(["check"]).arg(&file).output().unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert_ne!(out.status.code(), Some(0), "非 UTF-8 文件不应返回退出码 0");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stderr.is_empty() || !stdout.is_empty(),
        "非 UTF-8 文件应给出读取错误说明"
    );
    assert!(
        !stderr.contains("panicked at") && !stdout.contains("panicked at"),
        "不应 panic: stdout={stdout} stderr={stderr}"
    );
}

// --- A16: 诊断输出 ---

#[test]
fn a16_human_format_and_exit_code_1() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("human_fmt");
    let file = dir.join("err.x");
    fs::write(&file, "fn f() {\n    const a = 1;\n}\n").unwrap();

    let out = Command::new(&bin).args(["check"]).arg(&file).output().unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(out.status.code(), Some(1));
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // 期望格式: 文件:行:列: error X0021: 说明
    assert!(
        combined.contains(":2:16: error X0021:"),
        "人读格式不符合规范，实际输出:\n{combined}"
    );
    assert!(
        combined.contains("hint:"),
        "人读格式应包含提示行，实际输出:\n{combined}"
    );
}

#[test]
fn a16_json_format_fields_and_unicode_col() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("json_fmt");
    let file = dir.join("uni.x");
    // 第 2 行: "    const s = \"你好\" ;"
    // 列号按 Unicode 字符从 1 计数：
    // 1..4: 4 spaces
    // 5..9: const
    // 10: space
    // 11: s
    // 12: space
    // 13: =
    // 14: space
    // 15: "
    // 16: 你
    // 17: 好
    // 18: "
    // 19: space
    // 20: ;
    fs::write(&file, "fn f() {\n    const s = \"你好\" ;\n}\n").unwrap();

    let out = Command::new(&bin)
        .args(["check"])
        .arg(&file)
        .arg("--json")
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "应每条诊断一行 JSON，实际:\n{stdout}");
    let line = lines[0];
    for key in ["\"file\":", "\"line\":", "\"col\":", "\"code\":", "\"message\":", "\"hint\":", "\"fix\":"] {
        assert!(line.contains(key), "JSON 缺少字段 {key}，实际: {line}");
    }
    assert!(line.contains("\"code\":\"X0021\""), "错误码应为 X0021，实际: {line}");
    assert!(line.contains("\"line\":2"), "行号应为 2，实际: {line}");
    assert!(
        line.contains("\"col\":20"),
        "列号应按 Unicode 字符计为 20（而非 UTF-8 字节 24），实际: {line}"
    );
}

#[test]
fn a16_exit_codes_0_and_2() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("exit_codes");
    let ok_file = dir.join("ok.x");
    fs::write(&ok_file, "fn fine() {\n}\n").unwrap();

    // 正常文件 -> 0
    let out_ok = Command::new(&bin).args(["check"]).arg(&ok_file).output().unwrap();
    assert_eq!(out_ok.status.code(), Some(0));

    // 不存在的文件 -> 2
    let missing = dir.join("does_not_exist.x");
    let out_missing = Command::new(&bin).args(["check"]).arg(&missing).output().unwrap();
    assert_eq!(out_missing.status.code(), Some(2));

    // 参数不对 -> 2
    let out_bad_arg = Command::new(&bin).args(["check"]).output().unwrap();
    assert_eq!(out_bad_arg.status.code(), Some(2));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a16_directory_recursive_discovery() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("recursive");
    let sub = dir.join("a").join("b");
    fs::create_dir_all(&sub).unwrap();
    fs::write(dir.join("ok.x"), "fn ok() {\n}\n").unwrap();
    fs::write(sub.join("bad.x"), "fn bad() {\n    const a = 1;\n}\n").unwrap();
    // 非 .x 文件应被忽略
    fs::write(sub.join("ignore.txt"), "not valid x ;;; @@@").unwrap();

    let out = Command::new(&bin)
        .args(["check"])
        .arg(&dir)
        .arg("--json")
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(out.status.code(), Some(1), "应递归发现子目录中的 bad.x");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("bad.x") && stdout.contains("X0021"), "实际输出:\n{stdout}");
    assert!(!stdout.contains("ignore.txt"), "不应检查非 .x 文件:\n{stdout}");
}

#[allow(dead_code)]
fn _unused(_: &Path) {}
