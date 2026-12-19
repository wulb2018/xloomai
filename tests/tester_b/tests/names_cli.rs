//! E14：`x check` 只报选中文件的错误；检查目录时报出全部文件（含 `x.pack`）。
//! 随意改坏的小包不能崩溃，也不能超过 10 秒还不结束。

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

struct Out {
    code: i32,
    stdout: String,
}

fn e14(name: &str) -> PathBuf {
    Path::new("tests")
        .join("tester_b")
        .join("cases")
        .join("m2")
        .join("e14-cli")
        .join(name)
}

fn run_x(args: &[String]) -> Out {
    let bin = x_bin();
    assert!(bin.is_file(), "找不到已构建的 {}", bin.display());
    let mut child = Command::new(&bin)
        .args(args)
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
                panic!("x check 超过 10 秒没有结束：{args:?}");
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
    Out { code, stdout }
}

fn check(path: PathBuf) -> Out {
    let text = path.to_string_lossy().replace('\\', "/");
    run_x(&[String::from("check"), text])
}

#[test]
fn one_file_reports_only_that_files_name_errors() {
    let out = check(e14("per-file").join("a.x"));
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(out.stdout.contains("missing_a"), "{}", out.stdout);
    assert!(out.stdout.contains("X0170"), "{}", out.stdout);
    assert!(
        !out.stdout.contains("missing_b"),
        "检查 a.x 不应报另一个文件的名字错误：{}",
        out.stdout
    );
}

#[test]
fn directory_reports_every_file_including_the_manifest() {
    let per = check(e14("per-file"));
    assert!(per.stdout.contains("missing_a"), "{}", per.stdout);
    assert!(per.stdout.contains("missing_b"), "{}", per.stdout);

    let pack = check(e14("with-pack-error"));
    assert!(pack.stdout.contains("x.pack"), "目录检查应包含 x.pack：{}", pack.stdout);
    assert!(pack.stdout.contains("X0150"), "{}", pack.stdout);
    assert!(pack.stdout.contains("X0102"), "{}", pack.stdout);
    assert!(
        !pack.stdout.contains("ghost"),
        "清单有错时不应做名字解析：{}",
        pack.stdout
    );
    assert!(!pack.stdout.contains("X0170"), "{}", pack.stdout);
}

#[test]
fn one_file_also_reports_other_files_syntax_errors_and_the_manifest() {
    let out = check(e14("with-pack-error").join("a.x"));
    assert!(out.stdout.contains("X0102"), "{}", out.stdout);
    assert!(
        out.stdout.contains("b.x"),
        "别的文件有语法错误时也要报出来：{}",
        out.stdout
    );
    assert!(!out.stdout.contains("ghost"), "{}", out.stdout);
    assert!(
        out.stdout.contains("X0150"),
        "检查单个源文件时，x.pack 的错误也要报出来：{}",
        out.stdout
    );
}

#[test]
fn syntax_error_skips_name_resolution() {
    let out = check(e14("syntax-skips-names"));
    assert!(out.stdout.contains("X0102"), "{}", out.stdout);
    assert!(
        !out.stdout.contains("X0170"),
        "有语法错误时不应报未定义的名字：{}",
        out.stdout
    );
    assert!(!out.stdout.contains("not_defined"), "{}", out.stdout);
}

#[test]
fn broken_packages_finish_without_crashing() {
    for name in ["broken-delete", "broken-dup", "broken-rename"] {
        let _ = check(e14(name));
    }
}
