//! T15：随意改坏类型、字面量、运算符、效应关键字时，`x check` 不能崩溃，也不能超过 10 秒还不结束。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn x_bin() -> PathBuf {
    let name = if cfg!(windows) { "x.exe" } else { "x" };
    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
        PathBuf::from(dir).join("debug").join(name)
    } else {
        repo().join("target").join("debug").join(name)
    }
}

fn check(path: &Path) -> (i32, String, String) {
    let bin = x_bin();
    assert!(bin.is_file(), "找不到已构建的 {}", bin.display());
    let text = path.to_string_lossy().replace('\\', "/");
    let mut child = Command::new(&bin)
        .args(["check", &text])
        .current_dir(repo())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("启动 {}：{e}", bin.display()));
    let mut stdout_pipe = child.stdout.take().expect("stdout");
    let mut stderr_pipe = child.stderr.take().expect("stderr");
    let stdout_thread = std::thread::spawn(move || {
        let mut s = String::new();
        stdout_pipe.read_to_string(&mut s).expect("读 stdout");
        s
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut s = String::new();
        stderr_pipe.read_to_string(&mut s).expect("读 stderr");
        s
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() > Duration::from_secs(10) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("x check 超过 10 秒没有结束：{text}");
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!("等待 x check：{e}"),
        }
    };
    let stdout = stdout_thread.join().expect("stdout 线程");
    let stderr = stderr_thread.join().expect("stderr 线程");
    let crashed = stderr.contains("panicked") || stderr.contains("stack backtrace");
    assert!(!crashed, "x check 崩溃了\n{stderr}");
    let code = status.code().unwrap_or(101);
    assert!(
        code == 0 || code == 1,
        "退出码 {code}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    (code, stdout, stderr)
}

fn write_case(dir: &Path, name: &str, src: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, src.replace("\r\n", "\n")).unwrap_or_else(|e| panic!("写 {name}：{e}"));
    path
}

#[test]
fn mangled_types_literals_operators_and_effects_finish() {
    let dir = std::env::temp_dir().join(format!("x-m2t-robust-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut nested = String::from("I64");
    for _ in 0..80 {
        nested = format!("List[{nested}]");
    }
    let sources = [
        ("types.x", format!("fn f(x: {nested}) {{\n    log(\"x\")\n}}\n")),
        (
            "literal.x",
            "fn f() -> U8 {\n    const n: U8 = 999999999999999999999999999999\n    return n\n}\n".into(),
        ),
        (
            "ops.x",
            "fn f() -> I64 {\n    return (1 + + 2) * - - 3 % true\n}\n".into(),
        ),
        (
            "effects.x",
            "fn f() {\n    do pay fire f() within 1tok compensate undo f()\n}\n".into(),
        ),
        (
            "together.x",
            "fn f() {\n    together {\n        a: 1 +\n        b: pay\n    }\n}\n".into(),
        ),
        (
            "match.x",
            "fn f(n: I64) {\n    match n {\n        1 => match n { 2 => 3\n    }\n}\n".into(),
        ),
    ];
    for (name, src) in &sources {
        let path = write_case(&dir, name, src);
        let _ = check(&path);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
