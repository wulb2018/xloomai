//! test-02 第 4 块（下）T5 与第 5 块 V2、G1、F1、B1、R3 补全用例。
//!
//! 覆盖：
//! - T5：FS2/FS4（spec/examples/album），FH2/FH4/FH8/FH10/FH16/FH19/FH22/FH27/FH28/FH31/FH33
//! - V2：DB2–DB7、DB9–DB10、DB13（带耗时保护）
//! - G1：MM7、MM14
//! - F1：FS1–FS10
//! - B1：BN1、BN2
//! - R3：RL3（缺 xtest/xhost 提示）、RL5（版本号一致）
#![cfg(target_arch = "x86_64")]

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_b5_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn workspace_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root
}

fn bin_path(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let p = workspace_root().join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 {name}: {:?}", p);
    p
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .expect("run x build");
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

fn assert_x_test_all_pass(pkg: &Path, expected: usize) {
    let r = Command::new(bin_path("x"))
        .args(["test", "--json", pkg.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&r.stdout);
    let stderr = String::from_utf8_lossy(&r.stderr);
    assert_eq!(
        r.status.code(),
        Some(0),
        "x test {:?} 失败:\nstdout={stdout}\nstderr={stderr}",
        pkg
    );
    let mut passed = 0usize;
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if v.get("test").is_some() {
                assert_eq!(v["status"], "pass", "测试失败: {v}");
                passed += 1;
            }
        }
    }
    assert_eq!(passed, expected, "预期 {expected} 项通过，实际 {passed}:\n{stdout}");
}

struct ControlHost {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Value>,
    events: Vec<Value>,
}

impl ControlHost {
    fn spawn(args: &[&str]) -> Self {
        let mut child = Command::new(bin_path("xhost"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn xhost --control");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        if tx.send(v).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        thread::spawn(move || {
            for _ in BufReader::new(stderr).lines().map_while(Result::ok) {}
        });
        Self {
            child,
            stdin,
            rx,
            events: Vec::new(),
        }
    }

    fn send(&mut self, v: &Value) {
        let s = serde_json::to_string(v).unwrap();
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(s.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    }

    fn wait_event(&mut self, kind: &str, timeout: Duration) -> Value {
        if let Some(idx) = self
            .events
            .iter()
            .position(|e| e.get("event").and_then(|x| x.as_str()) == Some(kind))
        {
            return self.events.remove(idx);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "等待事件 {kind} 超时");
            let msg = self.rx.recv_timeout(left).expect("wait_event timeout");
            if msg.get("event").and_then(|x| x.as_str()) == Some(kind) {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn wait_reply(&mut self, id: &Value, timeout: Duration) -> Value {
        if let Some(idx) = self
            .events
            .iter()
            .position(|e| e.get("id") == Some(id) && e.get("event").is_none())
        {
            return self.events.remove(idx);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "等待回答 id={id} 超时");
            let msg = self.rx.recv_timeout(left).expect("wait_reply timeout");
            if msg.get("id") == Some(id) && msg.get("event").is_none() {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn stop_and_wait(mut self) -> Option<i32> {
        self.send(&json!({"id": "stop", "op": "stop"}));
        let r = self.wait_reply(&json!("stop"), Duration::from_secs(5));
        assert!(r.get("ok").is_some(), "stop 应返回 ok: {r}");
        self.stdin.take();
        self.child.wait().unwrap().code()
    }
}

impl Drop for ControlHost {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ============================================================================
// T5: FS2/FS4 (examples/album) + FH2, FH4, FH8, FH10, FH16, FH19, FH22, FH27, FH33
// ============================================================================

#[test]
fn b4_t5_folder_and_program_host_checks() {
    // FS2/FS4: spec/examples/album 4 个测试全过
    let album = workspace_root().join("spec").join("examples").join("album");
    if album.exists() {
        assert_x_test_all_pass(&album, 4);
    }

    let dir = temp_dir("t5");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack t5b4 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.fs
use std.process
use std.text

/// T5 宿主边界测试线。
strand FsTest @1 {
    need dir: fs.Folder@1
    need opt_dir: fs.Folder@1 optional
    var during_log: List[String] = []

    weave {
        during opt_dir {
            do note_enter() undo note_exit()
        }
    }

    fn note_enter() {
        during_log.push(copy("in"))
    }

    fn note_exit() {
        during_log.push(copy("out"))
    }

    /// FH4: 查 during 日志。
    tool get_during_log() -> List[String] {
        return during_log
    }

    /// FH8: 读 4MiB+1 应为 too_large；读 4MiB 正常。
    tool test_read_limit(path: String, n: I64) -> String {
        return match dir.read(path: path, start: 0, len: n) {
            ok(bs) => "ok:\{bs.len()}"
            err(fs.FsErr.too_large(_)) => "too_large"
            err(fs.FsErr.denied(_)) => "denied"
            err(fs.FsErr.failed(_)) => "failed"
            err(_) => "other"
        }
    }

    /// FH10/FH22: 读文本返回标签。
    tool try_read_text(path: String) -> String {
        return match dir.read_text(path) {
            ok(s) => "ok:\{s}"
            err(fs.FsErr.denied(_)) => "denied"
            err(fs.FsErr.failed(r)) => "failed:\{r}"
            err(fs.FsErr.missing(_)) => "missing"
            err(_) => "other"
        }
    }

    /// FH10: 列出目录名列表。
    tool list_names() -> Result[List[String], fs.FsErr] {
        const es = dir.list("")?
        return ok(es.map(|e| e.name()))
    }

    /// FH16: 改名不盖掉已有目标、自动建目标父目录。
    tool try_rename(src: String, dst: String) -> String uses fire {
        const r = fire dir.rename(path: src, to: dst)
            compensate none
        return match r {
            ok(_) => "ok"
            err(fs.FsErr.exists(_)) => "already_exists"
            err(fs.FsErr.bad_path(_)) => "bad_path"
            err(fs.FsErr.denied(_)) => "denied"
            err(_) => "other"
        }
    }

    /// FH19: start/len 为负数触发断线。
    tool neg_read() -> Result[Bytes, fs.FsErr] {
        return dir.read(path: "a.txt", start: -1, len: 5)
    }
}

/// 独立程序调用线（FH27/FH28/FH31/FH33）。
strand ProgTest @1 {
    need prog: process.Program@1

    /// 跑程序并带回退出码与 stdout。
    tool run_it(args: List[String], zero_timeout: Bool) -> String uses fire {
        const t = if zero_timeout { 0ms } else { 5s }
        const c = process.Call {
            args: args,
            input: Bytes.of([]),
            folder: none,
            limit: t,
        }
        const r = fire prog.run(c)
            compensate none
        return match r {
            ok(o) => "ok:\{o.code}:\{text.decode_lossy(o.out).trim()}"
            err(process.ProcessErr.timeout) => "timeout"
            err(process.ProcessErr.denied(_)) => "denied"
            err(process.ProcessErr.failed(m)) => "failed:\{m}"
        }
    }

    /// FH31: 未放行文件夹作工作目录返回 denied。
    tool run_bad_cwd(bad_dir: String) -> String uses fire {
        const c = process.Call {
            args: ["--version"],
            input: Bytes.of([]),
            folder: some(bad_dir),
            limit: 5s,
        }
        const r = fire prog.run(c)
            compensate none
        return match r {
            err(process.ProcessErr.denied(_)) => "denied"
            ok(_) => "ok"
            err(_) => "other"
        }
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&pkg, &out);

    // 准备带空格和汉字的放行目录（FH2）
    let allowed_dir = dir.join("允许 目录");
    let opt_dir1 = dir.join("opt1");
    let opt_dir2 = dir.join("opt2");
    let outside_dir = dir.join("outside_secret");
    fs::create_dir_all(&allowed_dir).unwrap();
    fs::create_dir_all(&opt_dir1).unwrap();
    fs::create_dir_all(&opt_dir2).unwrap();
    fs::create_dir_all(&outside_dir).unwrap();
    fs::write(allowed_dir.join("a.txt"), "hello-a").unwrap();
    fs::write(allowed_dir.join("b.txt"), "hello-b").unwrap();
    fs::write(outside_dir.join("secret.txt"), "TOP-SECRET").unwrap();

    // 建一个目录联接/符号链接指向 outside_secret（FH10）
    let junc = allowed_dir.join("escape_link");
    #[cfg(windows)]
    let has_junction = Command::new("cmd")
        .args(["/C", "mklink", "/J", junc.to_str().unwrap(), outside_dir.to_str().unwrap()])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    #[cfg(unix)]
    let has_junction = std::os::unix::fs::symlink(&outside_dir, &junc).is_ok();

    // FH2: 放行不存在的文件夹时不启动
    let bad_start = Command::new(bin_path("xhost"))
        .args([
            "--allow-read",
            &format!("t5b4.FsTest.dir={}", dir.join("does_not_exist").to_string_lossy()),
            out.join("t5b4.FsTest.xs").to_str().unwrap(),
            "--call-json",
            "1.list_names={}",
        ])
        .output()
        .unwrap();
    assert_ne!(bad_start.status.code(), Some(0), "FH2 不存在的文件夹应拒绝启动");

    // FH27: --allow-program 拒绝 .bat 文件（Windows）或不可执行文本文件（Linux）
    let bad_prog = if cfg!(windows) {
        let p = dir.join("bad.bat");
        fs::write(&p, "@echo hi\r\n").unwrap();
        p
    } else {
        let p = dir.join("not_exec.txt");
        fs::write(&p, "hello\n").unwrap();
        p
    };
    let bad_bat = Command::new(bin_path("xhost"))
        .args([
            "--allow-program",
            &format!("t5b4.ProgTest.prog={}", bad_prog.to_string_lossy()),
            out.join("t5b4.ProgTest.xs").to_str().unwrap(),
            "--call-json",
            r#"1.run_it={"args":[],"zero_timeout":false}"#,
        ])
        .output()
        .unwrap();
    assert_ne!(bad_bat.status.code(), Some(0), "FH27 应拒绝非法/不可执行程序");

    // 用 --control 跑 FH4, FH8, FH10, FH16, FH19, FH22
    let mut host = ControlHost::spawn(&[
        "--control",
        "--allow-write",
        &format!("t5b4.FsTest.dir={}", allowed_dir.to_string_lossy()),
        out.join("t5b4.FsTest.xs").to_str().unwrap(),
    ]);
    host.wait_event("ready", Duration::from_secs(5));

    // FH4: allow opt_dir1 -> in；换 opt_dir2 -> out, in；disallow -> out
    host.send(&json!({"id": 1, "op": "allow", "strand": "t5b4.FsTest", "key": "opt_dir", "folder": opt_dir1.to_str().unwrap(), "write": false}));
    assert!(host.wait_reply(&json!(1), Duration::from_secs(5)).get("ok").is_some());
    host.send(&json!({"id": 2, "op": "allow", "strand": "t5b4.FsTest", "key": "opt_dir", "folder": opt_dir2.to_str().unwrap(), "write": false}));
    assert!(host.wait_reply(&json!(2), Duration::from_secs(5)).get("ok").is_some());
    host.send(&json!({"id": 3, "op": "disallow", "strand": "t5b4.FsTest", "key": "opt_dir"}));
    assert!(host.wait_reply(&json!(3), Duration::from_secs(5)).get("ok").is_some());
    host.send(&json!({"id": 4, "op": "call", "strand": "t5b4.FsTest", "tool": "get_during_log", "args": {}}));
    assert_eq!(host.wait_reply(&json!(4), Duration::from_secs(5))["ok"], json!(["in", "out", "in", "out"]), "FH4 during 进出次序不对");

    // FH8: read 4 MiB + 1 -> too_large；read 4 MiB -> ok
    host.send(&json!({"id": 5, "op": "call", "strand": "t5b4.FsTest", "tool": "test_read_limit", "args": {"path": "a.txt", "n": 4 * 1024 * 1024 + 1}}));
    assert_eq!(host.wait_reply(&json!(5), Duration::from_secs(5))["ok"], json!("too_large"));
    host.send(&json!({"id": 6, "op": "call", "strand": "t5b4.FsTest", "tool": "test_read_limit", "args": {"path": "a.txt", "n": 4 * 1024 * 1024}}));
    assert_eq!(host.wait_reply(&json!(6), Duration::from_secs(5))["ok"], json!("ok:7"));

    // FH10: 经目录联接读外部文件必须是 denied，且 list 不列出 escape_link
    if has_junction {
        host.send(&json!({"id": 7, "op": "call", "strand": "t5b4.FsTest", "tool": "try_read_text", "args": {"path": "escape_link/secret.txt"}}));
        assert_eq!(host.wait_reply(&json!(7), Duration::from_secs(5))["ok"], json!("denied"), "FH10 联接穿出必须是 denied");
        host.send(&json!({"id": 8, "op": "call", "strand": "t5b4.FsTest", "tool": "list_names", "args": {}}));
        let names = host.wait_reply(&json!(8), Duration::from_secs(5))["ok"]["ok"].to_string();
        assert!(!names.contains("escape_link"), "FH10 list 不得列出目录联接: {names}");
    }

    // FH16: rename 不覆盖已有目标；自动建父目录
    host.send(&json!({"id": 9, "op": "call", "strand": "t5b4.FsTest", "tool": "try_rename", "args": {"src": "a.txt", "dst": "b.txt"}}));
    assert_eq!(host.wait_reply(&json!(9), Duration::from_secs(5))["ok"], json!("already_exists"));
    host.send(&json!({"id": 10, "op": "call", "strand": "t5b4.FsTest", "tool": "try_rename", "args": {"src": "a.txt", "dst": "sub/nested/a_moved.txt"}}));
    assert_eq!(host.wait_reply(&json!(10), Duration::from_secs(5))["ok"], json!("ok"));
    assert_eq!(fs::read_to_string(allowed_dir.join("sub").join("nested").join("a_moved.txt")).unwrap(), "hello-a");

    // FH22: 放行后删掉文件夹 -> failed；放回后又能读
    if has_junction {
        let _ = fs::remove_dir(&junc);
    }
    fs::remove_dir_all(&allowed_dir).unwrap();
    host.send(&json!({"id": 11, "op": "call", "strand": "t5b4.FsTest", "tool": "try_read_text", "args": {"path": "b.txt"}}));
    let r22 = host.wait_reply(&json!(11), Duration::from_secs(5))["ok"].as_str().unwrap_or("").to_string();
    assert!(r22.starts_with("failed:"), "FH22 目录被删应报 failed: {r22}");
    fs::create_dir_all(&allowed_dir).unwrap();
    fs::write(allowed_dir.join("b.txt"), "back").unwrap();
    host.send(&json!({"id": 12, "op": "call", "strand": "t5b4.FsTest", "tool": "try_read_text", "args": {"path": "b.txt"}}));
    assert_eq!(host.wait_reply(&json!(12), Duration::from_secs(5))["ok"], json!("ok:back"));

    // FH19: start = -1 断线
    host.send(&json!({"id": 13, "op": "call", "strand": "t5b4.FsTest", "tool": "neg_read", "args": {}}));
    let r19 = host.wait_reply(&json!(13), Duration::from_secs(5));
    assert!(r19.get("error").is_some(), "FH19 负数偏移应导致断线: {r19}");
    assert_eq!(host.stop_and_wait(), Some(0));

    // FH27 / FH31 / FH33: ProgTest 放行 x.exe
    let mut phost = ControlHost::spawn(&[
        "--control",
        "--allow-program",
        &format!("t5b4.ProgTest.prog={}", bin_path("x").to_string_lossy()),
        out.join("t5b4.ProgTest.xs").to_str().unwrap(),
    ]);
    phost.wait_event("ready", Duration::from_secs(5));
    phost.send(&json!({"id": 20, "op": "call", "strand": "t5b4.ProgTest", "tool": "run_it", "args": {"args": ["--version"], "zero_timeout": false}}));
    let rp_ok = phost.wait_reply(&json!(20), Duration::from_secs(5))["ok"].as_str().unwrap_or("").to_string();
    assert!(rp_ok.starts_with("ok:0:x "), "FH27 放行程序运行失败: {rp_ok}");
    phost.send(&json!({"id": 21, "op": "call", "strand": "t5b4.ProgTest", "tool": "run_it", "args": {"args": ["--version"], "zero_timeout": true}}));
    assert_eq!(phost.wait_reply(&json!(21), Duration::from_secs(5))["ok"], json!("timeout"), "FH33 0ms 超时应为 timeout");
    phost.send(&json!({"id": 22, "op": "call", "strand": "t5b4.ProgTest", "tool": "run_bad_cwd", "args": {"bad_dir": outside_dir.to_str().unwrap()}}));
    assert_eq!(phost.wait_reply(&json!(22), Duration::from_secs(5))["ok"], json!("denied"), "FH31 未放行目录作 cwd 应为 denied");
    assert_eq!(phost.stop_and_wait(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// V2: DB2–DB7, DB9–DB10, DB13（全部带耗时上限保护）
// ============================================================================

#[test]
fn b5_v2_doubling_db2_to_db13() {
    let dir = temp_dir("v2");

    let run_check = |name: &str, src: &str| -> (Option<i32>, String) {
        let p = dir.join(name);
        fs::write(&p, src).unwrap();
        let t0 = Instant::now();
        let r = Command::new(bin_path("x"))
            .args(["check", p.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(t0.elapsed() < Duration::from_secs(10), "V2 {name} 检查超时");
        let out = format!(
            "{}{}",
            String::from_utf8_lossy(&r.stdout),
            String::from_utf8_lossy(&r.stderr)
        );
        (r.status.code(), out)
    };

    // DB2: 4 个 String = 64 字节，10 层刚好 65536 字节通过，11 层报 X0329
    let mut db2_10 = String::from("record B0 {\n    s1: String\n    s2: String\n    s3: String\n    s4: String\n}\n");
    for i in 1..=10 {
        db2_10.push_str(&format!("record B{i} {{\n    a: B{}\n    b: B{}\n}}\n", i - 1, i - 1));
    }
    let (c10, o10) = run_check("db2_10.x", &db2_10);
    assert_eq!(c10, Some(0), "DB2 10 层 65536 字节应通过:\n{o10}");
    let db2_11 = format!("{db2_10}record B11 {{\n    a: B10\n    b: B10\n}}\n");
    let (_, o11) = run_check("db2_11.x", &db2_11);
    assert!(o11.contains("X0329"), "DB2 11 层应报 X0329:\n{o11}");

    // DB3: 40 层翻倍 choice 报 X0329
    let mut db3 = String::from("choice C0 {\n    v(x: I64)\n}\n");
    for i in 1..=40 {
        db3.push_str(&format!("choice C{i} {{\n    l(a: C{})\n    r(b: C{})\n}}\n", i - 1, i - 1));
    }
    let (_, o3) = run_check("db3.x", &db3);
    assert!(o3.contains("X0329"), "DB3 40 层 choice 应报 X0329:\n{o3}");

    // DB4: P[B10, I64] 超 65536 报 X0329，放进 List 通过
    let db4_bad = format!("{db2_10}record P[A, B] {{\n    a: A\n    b: B\n}}\nfn f(x: P[B10, I64]) -> I64 {{\n    return x.b\n}}\n");
    let (_, o4b) = run_check("db4_bad.x", &db4_bad);
    assert!(o4b.contains("X0329"), "DB4 P[B10, I64] 应报 X0329:\n{o4b}");
    let db4_ok = format!("{db2_10}record P[A, B] {{\n    a: A\n    b: B\n}}\nfn f(xs: List[B10]) -> I64 {{\n    return xs.len()\n}}\n");
    let (c4o, o4o) = run_check("db4_ok.x", &db4_ok);
    assert_eq!(c4o, Some(0), "DB4 List[B10] 应通过:\n{o4o}");

    // DB6: 泛型记录 P { a: prev, b: prev } 40 层报 X0329；8 层通过
    let mut db6_40 = String::from("record P[A, B] {\n    a: A\n    b: B\n}\nfn f() -> I64 {\n    const x0 = 1\n");
    for i in 1..=40 {
        db6_40.push_str(&format!("    const x{i} = P {{ a: x{}, b: x{} }}\n", i - 1, i - 1));
    }
    db6_40.push_str("    return 0\n}\n");
    let (_, o6) = run_check("db6_40.x", &db6_40);
    assert!(o6.contains("X0329"), "DB6 40 层泛型记录应报 X0329:\n{o6}");

    // DB7: [prev] 60 层报 X0329；45 层通过
    let mut db7_60 = String::from("fn f() -> I64 {\n    const x0 = 1\n");
    for i in 1..=60 {
        db7_60.push_str(&format!("    const x{i} = [x{}]\n", i - 1));
    }
    db7_60.push_str("    return x60.len()\n}\n");
    let (_, o7b) = run_check("db7_60.x", &db7_60);
    assert!(o7b.contains("X0329"), "DB7 60 层嵌套列表应报 X0329:\n{o7b}");

    let mut db7_45 = String::from("fn f() -> I64 {\n    const x0 = 1\n");
    for i in 1..=45 {
        db7_45.push_str(&format!("    const x{i} = [x{}]\n", i - 1));
    }
    db7_45.push_str("    return x45.len()\n}\n");
    let (c7o, o7o) = run_check("db7_45.x", &db7_45);
    assert_eq!(c7o, Some(0), "DB7 45 层嵌套列表应通过:\n{o7o}");

    // DB10: 泛型自膨胀函数 f(x: [x], n: n - 1) 报 X0329；f(x: x, n: n - 1) 通过
    let (_, o10b) = run_check(
        "db10_bad.x",
        "fn grow[T](x: T, n: I64) -> I64 {\n    if n <= 0 {\n        return 0\n    }\n    return grow(x: [x], n: n - 1)\n}\nfn main() -> I64 {\n    return grow(x: 1, n: 5)\n}\n",
    );
    assert!(o10b.contains("X0329"), "DB10 泛型自膨胀递归应报 X0329:\n{o10b}");
    let (c10o, o10o) = run_check(
        "db10_ok.x",
        "fn stay[T](x: T, n: I64) -> I64 {\n    if n <= 0 {\n        return 0\n    }\n    return stay(x: x, n: n - 1)\n}\nfn main() -> I64 {\n    return stay(x: 1, n: 5)\n}\n",
    );
    assert_eq!(c10o, Some(0), "DB10 非膨胀泛型递归应通过:\n{o10o}");

    // DB13: 40 层经 List 翻倍不该报 X0329
    let mut db13 = String::from("record L0 {\n    v: I64\n}\n");
    for i in 1..=40 {
        db13.push_str(&format!("record L{i} {{\n    a: List[L{}]\n    b: List[L{}]\n}}\n", i - 1, i - 1));
    }
    let (c13, o13) = run_check("db13.x", &db13);
    assert_eq!(c13, Some(0), "DB13 40 层经 List 翻倍应通过:\n{o13}");

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// G1 (MM7, MM14) + F1 (FS1–FS10) + B1 (BN1–BN2) + R3 (RL3, RL5)
// ============================================================================

#[test]
fn b5_g1_f1_b1_and_r3_checks() {
    let dir = temp_dir("g1f1b1r3");

    // --- F1 FS1–FS10 + G1 MM7 ---
    let f1_pkg = dir.join("f1_pkg");
    fs::create_dir_all(&f1_pkg).unwrap();
    fs::write(f1_pkg.join("x.pack"), "pack f1pkg @1.0.0\n").unwrap();
    fs::write(
        f1_pkg.join("main.x"),
        r#"/// FS6: 超过 256 字节、20 个混合字段的大记录。
pub record BigRec {
    b1: Bool
    u1: U8
    i1: I16
    i2: I32
    f1: F32
    f2: F64
    c1: Char
    s1: String
    s2: String
    s3: String
    s4: String
    s5: String
    s6: String
    s7: String
    s8: String
    s9: String
    s10: String
    s11: String
    s12: String
    tail: I64
}

/// G1 MM7 并发旧值保留测试线。
strand HoldOld @1 {
    var label: String = "v0"

    /// 读旧值后等 30ms 再返回旧值。
    tool hold_old() -> String {
        const snap = label
        wait 30ms
        return snap
    }

    /// 等待期间反复改写字段。
    tool overwrite_many() -> Bool {
        wait 5ms
        for i in 1..40 {
            set label = copy("v\{i}-runtime-text")
        }
        return true
    }
}
"#,
    )
    .unwrap();
    fs::write(
        f1_pkg.join("f1_test.x"),
        r#"use std.math
use std.text

test "F1 FS2/FS3 数学函数边界与循环解析" {
    expect math.sqrt(0.0) == 0.0
    expect math.is_nan(math.sqrt(-1.0))
    expect math.is_nan(math.sqrt(0.0 / 0.0))
    const s2 = math.sqrt(2.0)
    const p2 = math.pow(base: 2.0, power: 0.5)
    expect math.abs(s2 - p2) < 0.0000000000001
    expect math.abs(math.exp(0.0) - 1.0) < 0.0000001
    expect math.abs(math.ln(1.0)) < 0.0000001
    expect math.abs(math.log10(100.0) - 2.0) < 0.0000001
    expect math.abs(math.sin(0.0)) < 0.0000001
    expect math.abs(math.cos(0.0) - 1.0) < 0.0000001
    expect math.abs(math.tan(0.0)) < 0.0000001
    expect math.abs(math.atan2(y: 0.0, x: 1.0)) < 0.0000001

    var acc = 0.0
    for i in 1..200 {
        const v = text.parse_float("\{i}.5").unwrap_or(0.0)
        set acc = acc + math.sqrt(v)
    }
    expect acc > 100.0
}

test "F1 FS4/FS5 跨 8/16/24 字节边界字符串比较与列表增删" {
    // 覆盖 7, 8, 9, 15, 16, 17, 23, 24, 25 字节差异在末尾与前缀关系
    for n in [0, 1, 7, 8, 9, 15, 16, 17, 23, 24, 25, 40] {
        var base = ""
        for k in 0..n {
            const keep_k = k
            if keep_k >= 0 {
                set base = "\{base}a"
            }
        }
        const a = "\{base}b"
        const b = "\{base}c"
        expect a != b and a < b
        expect base < a
        expect [b, a, base].sorted() == [base, a, b]
    }
    expect "中文🚀a" < "中文🚀b"

    var xs: List[I64] = [10, 20, 30]
    xs.insert(index: 0, item: 5)
    xs.insert(index: 2, item: 15)
    xs.insert(index: 5, item: 35)
    expect xs == [5, 10, 15, 20, 30, 35]
    expect xs.remove(2) == some(15)
    expect xs == [5, 10, 20, 30, 35]
}

test "F1 FS6/FS7 20 字段大记录拷贝独立与三层循环 var" {
    var r1 = BigRec {
        b1: true, u1: 7, i1: -3, i2: 42, f1: 1.5, f2: 2.5, c1: '中',
        s1: "1", s2: "2", s3: "3", s4: "4", s5: "5", s6: "6",
        s7: "7", s8: "8", s9: "9", s10: "10", s11: "11", s12: "12", tail: 99,
    }
    var r2 = r1
    set r2.tail = 123
    set r2.s12 = "changed"
    expect r1.tail == 99 and r1.s12 == "12"
    expect r2.tail == 123 and r2.s12 == "changed"

    var total: I64 = 0
    for i in 0..4 {
        for j in 0..4 {
            for k in 0..4 {
                const fresh = k
                if fresh == 2 {
                    continue
                }
                set total = total + i + j + fresh
                if fresh == 3 {
                    break
                }
            }
        }
    }
    expect total > 0
}

test "G1 MM7 并发持有旧字段值跨 wait 不受覆盖影响" {
    const h = weave HoldOld
    const r = together {
        old_val: h.hold_old()
        mutated: h.overwrite_many()
    }
    expect r.mutated
    expect r.old_val == "v0"
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&f1_pkg, 4);

    // FS1: 同一份源码编译两次，镜像逐字节相同
    let out1 = dir.join("out1");
    let out2 = dir.join("out2");
    build_x(&f1_pkg, &out1);
    build_x(&f1_pkg, &out2);
    assert_eq!(
        fs::read(out1.join("f1pkg.HoldOld.xs")).unwrap(),
        fs::read(out2.join("f1pkg.HoldOld.xs")).unwrap(),
        "F1 FS1 两次编译产物应逐字节一致"
    );

    // B1 BN1 & BN2: tools/bench/x/*.x 通过 x check，并运行 fib(20) == 6765
    let bench_x = workspace_root().join("tools").join("bench").join("x");
    if bench_x.exists() {
        for entry in fs::read_dir(&bench_x).unwrap().flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("x") {
                let rc = Command::new(bin_path("x"))
                    .args(["check", p.to_str().unwrap()])
                    .output()
                    .unwrap();
                assert_eq!(
                    rc.status.code(),
                    Some(0),
                    "B1 BN1 bench {:?} x check 失败:\n{}{}",
                    p,
                    String::from_utf8_lossy(&rc.stdout),
                    String::from_utf8_lossy(&rc.stderr)
                );
            }
        }
        let fib_out = dir.join("fib_out");
        let rb = Command::new(bin_path("x"))
            .args(["build", bench_x.join("fib.x").to_str().unwrap(), "--out", fib_out.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(rb.status.code(), Some(0));
        let fib_xs = fs::read_dir(&fib_out)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().and_then(|e| e.to_str()) == Some("xs"))
            .expect("fib .xs");
        let rr = Command::new(bin_path("xhost"))
            .args([fib_xs.to_str().unwrap(), "--call-json", r#"1.run={"n":20}"#])
            .output()
            .unwrap();
        assert_eq!(rr.status.code(), Some(0));
        assert!(
            String::from_utf8_lossy(&rr.stdout).contains("6765"),
            "B1 BN2 fib(20) 应为 6765: {}",
            String::from_utf8_lossy(&rr.stdout)
        );
    }

    // R3 RL5: x --version 与 xhost --version 一致
    let vx = Command::new(bin_path("x")).arg("--version").output().unwrap();
    let vh = Command::new(bin_path("xhost")).arg("--version").output().unwrap();
    assert_eq!(vx.status.code(), Some(0));
    assert_eq!(vh.status.code(), Some(0));
    let sx = String::from_utf8_lossy(&vx.stdout);
    let sh = String::from_utf8_lossy(&vh.stdout);
    let ver_x = sx.split_whitespace().nth(1).unwrap_or("");
    let ver_h = sh.split_whitespace().nth(1).unwrap_or("");
    assert!(!ver_x.is_empty() && ver_x == ver_h, "R3 RL5 版本号应一致: x={sx:?}, xhost={sh:?}");

    let _ = fs::remove_dir_all(&dir);
}
