//! E1 / T2 测试共用：找 x / xhost，在临时目录里 build 和跑宿主。
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

pub fn cases(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("cases").join(rel)
}

pub fn workdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "x-e1-{}-{}-{}",
        tag,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn bin(name: &str) -> PathBuf {
    let file = if cfg!(windows) {
        format!("{name}{}", std::env::consts::EXE_SUFFIX)
    } else {
        name.to_string()
    };
    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
        PathBuf::from(dir).join("debug").join(&file)
    } else {
        repo().join("target").join("debug").join(file)
    }
}

pub fn x_bin() -> PathBuf {
    bin("x")
}

pub fn xhost_bin() -> PathBuf {
    bin("xhost")
}

pub fn with_cargo_path(cmd: &mut Command) {
    let mut cargo_bins = Vec::new();
    if let Some(home) = std::env::var_os("CARGO_HOME") {
        cargo_bins.push(PathBuf::from(home).join("bin"));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        cargo_bins.push(PathBuf::from(profile).join(".cargo").join("bin"));
    }
    let mut parts = cargo_bins;
    parts.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    cmd.env("PATH", std::env::join_paths(parts).unwrap());
}

pub fn run(bin: &Path, args: &[&str], cwd: &Path) -> Output {
    let mut cmd = Command::new(bin);
    with_cargo_path(&mut cmd);
    cmd.args(args).current_dir(cwd);
    cmd.output()
        .unwrap_or_else(|e| panic!("启动 {}：{e}", bin.display()))
}

pub fn x(args: &[&str]) -> Output {
    run(&x_bin(), args, &repo())
}

pub fn x_in(cwd: &Path, args: &[&str]) -> Output {
    run(&x_bin(), args, cwd)
}

pub fn xhost(args: &[&str]) -> Output {
    run(&xhost_bin(), args, &repo())
}

pub fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

pub fn both(out: &Output) -> String {
    format!("{}{}", stdout(out), stderr(out))
}

pub fn code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

pub fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let to = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

pub fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

pub fn git(cwd: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(cwd);
    cmd.env("GIT_AUTHOR_NAME", "tester-b");
    cmd.env("GIT_AUTHOR_EMAIL", "tester-b@example.invalid");
    cmd.env("GIT_COMMITTER_NAME", "tester-b");
    cmd.env("GIT_COMMITTER_EMAIL", "tester-b@example.invalid");
    cmd.env("GIT_CONFIG_NOSYSTEM", "1");
    cmd.output()
        .unwrap_or_else(|e| panic!("启动 git {args:?}：{e}"))
}

pub fn git_ok(cwd: &Path, args: &[&str]) -> String {
    let out = git(cwd, args);
    assert_eq!(
        code(&out),
        0,
        "git {args:?} 失败：{}{}",
        stdout(&out),
        stderr(&out)
    );
    stdout(&out)
}

pub fn git_init(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git_ok(dir, &["init", "-b", "main"]);
}

pub fn git_commit_all(dir: &Path, msg: &str) -> String {
    git_ok(dir, &["add", "-A"]);
    git_ok(dir, &["commit", "-m", msg, "--quiet"]);
    git_ok(dir, &["rev-parse", "HEAD"]).trim().to_string()
}

pub fn file_url(path: &Path) -> String {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut s = abs.to_string_lossy().replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("//?/") {
        s = stripped.to_string();
    }
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

pub fn encode_module(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            out.push(c);
        } else {
            out.push('_');
            out.push_str(&format!("{:x}", c as u32));
            out.push('_');
        }
    }
    out
}
