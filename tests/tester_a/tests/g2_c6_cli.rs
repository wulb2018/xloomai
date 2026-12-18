//! G2 C6 命令行测试：_test.x 与普通文件的区分、x parse 输出 Test( 与 desc:。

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
    let p = std::env::temp_dir().join(format!("x_tester_a_g2_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn c6_check_dir_distinguishes_test_file_and_normal_file() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("c6_check_dir");
    let src = "test \"demo\" {\n    expect true\n}\n";
    let test_file = dir.join("a_test.x");
    let normal_file = dir.join("a.x");
    fs::write(&test_file, src).unwrap();
    fs::write(&normal_file, src).unwrap();

    // a_test.x 单独检查应通过
    let out_test = Command::new(&bin).args(["check"]).arg(&test_file).output().unwrap();
    assert_eq!(
        out_test.status.code(),
        Some(0),
        "a_test.x 应通过: stdout={} stderr={}",
        String::from_utf8_lossy(&out_test.stdout),
        String::from_utf8_lossy(&out_test.stderr)
    );

    // 整个目录检查：a.x 报 X0026，a_test.x 不报错
    let out_dir = Command::new(&bin)
        .args(["check"])
        .arg(&dir)
        .arg("--json")
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(out_dir.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out_dir.stdout);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "应只有 a.x 报一条 X0026，实际:\n{stdout}");
    assert!(lines[0].contains("a.x"), "应报在 a.x: {}", lines[0]);
    assert!(!lines[0].contains("a_test.x"), "不应报在 a_test.x: {}", lines[0]);
    assert!(lines[0].contains("\"code\":\"X0026\""), "应报 X0026: {}", lines[0]);
}

#[test]
fn c6_parse_test_file_outputs_test_and_desc() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("c6_parse");
    let test_file = dir.join("a_test.x");
    fs::write(&test_file, "test \"面积检查\" {\n    expect 1 == 1\n}\n").unwrap();

    let out = Command::new(&bin).args(["parse"]).arg(&test_file).output().unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Test(") && stdout.contains("desc:"),
        "x parse a_test.x 输出应包含 Test( 和 desc:，实际:\n{stdout}"
    );
}
