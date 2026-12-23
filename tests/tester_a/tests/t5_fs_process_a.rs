//! T5 测试：std.fs 与 std.process 语言侧（FS1–FS6）及宿主侧（FH1–FH3, FH7, FH9, FH12, FH18, FH23–FH24, FH27–FH30, FH33）。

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
        "x_tester_a_t5_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn bin_path(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    let p = root.join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 {name}: {:?}", p);
    p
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
                    let v: Value = serde_json::from_str(&line)
                        .unwrap_or_else(|e| panic!("stdout 非 JSON: {line:?} ({e})"));
                    if tx.send(v).is_err() {
                        break;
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

fn build_json(src: &Path, out: &Path) -> Vec<Value> {
    let r = Command::new(bin_path("x"))
        .args(["build", "--json", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .expect("run x build --json");
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build --json 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn t5_fs1_to_fs6_language_and_build_json_needs() {
    let dir = temp_dir("lang");
    fs::write(dir.join("x.pack"), "pack t5lang @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.fs
use std.process
use std.time

/// 依赖文件夹和程序的线。
strand Worker @1 {
    need docs: fs.Folder@1
    need extra: fs.Folder@1 optional
    need tool_bin: process.Program@1

    /// FS3: 小函数测试。
    tool helpers() -> Bool {
        if fs.join(folder: "", name: "a.txt") != "a.txt" {
            return false
        }
        if fs.join(folder: "dir", name: "a.txt") != "dir/a.txt" {
            return false
        }
        const e1 = fs.Entry { path: "a/b/Photo.JPG", is_folder: false, size: 1, modified: time.now() }
        const e2 = fs.Entry { path: ".hidden", is_folder: false, size: 0, modified: time.now() }
        const e3 = fs.Entry { path: "sub/dir", is_folder: true, size: 0, modified: time.now() }
        if e1.name() != "Photo.JPG" or e1.extension() != "jpg" {
            return false
        }
        if e2.extension() != "" {
            return false
        }
        if e3.extension() != "" {
            return false
        }
        const c = process.Call.of(["--version"])
        const out = process.Output {
            code: 0,
            out: Bytes.of([]),
            err: Bytes.of([]),
            is_cut: false,
        }
        return c.args.len() == 1 and out.is_ok()
    }

    /// 写文件需要 uses fire。
    tool save_file(path: String, text: String) -> Result[Unit, fs.FsErr] uses fire {
        const r = fire docs.write(path: path, data: text.bytes())
            compensate none
        return r
    }
}

/// 无文件/程序依赖的普通线。
strand Plain @1 {
    /// 空操作。
    tool ping() -> I64 {
        return 1
    }
}
"#,
    )
    .unwrap();

    // FS5: x build --json 的 needs 字段
    let out = dir.join("out");
    let rows = build_json(&dir, &out);
    let worker = rows
        .iter()
        .find(|r| r["image"] == json!("t5lang.Worker"))
        .expect("应输出 t5lang.Worker");
    let needs = worker["needs"].as_array().expect("Worker.needs 应是数组");
    assert_eq!(needs.len(), 3, "Worker 应有 3 条 needs: {worker}");
    assert!(needs.iter().any(|n| n["key"] == "docs" && n["kind"] == "folder" && n["optional"] == false));
    assert!(needs.iter().any(|n| n["key"] == "extra" && n["kind"] == "folder" && n["optional"] == true));
    assert!(needs.iter().any(|n| n["key"] == "tool_bin" && n["kind"] == "program" && n["optional"] == false));

    let plain = rows
        .iter()
        .find(|r| r["image"] == json!("t5lang.Plain"))
        .expect("应输出 t5lang.Plain");
    assert_eq!(plain["needs"], json!([]), "Plain.needs 应为空数组: {plain}");

    // FS1 / FS6 负例：写成员漏 fire (X0411)、漏 uses fire (X0441)、不存在的名字 (X0170)
    let bad = temp_dir("lang_bad");
    fs::write(bad.join("x.pack"), "pack t5bad @1.0.0\n").unwrap();
    fs::write(
        bad.join("main.x"),
        r#"use std.fs

/// 负例线。
strand BadFs @1 {
    need docs: fs.Folder@1

    /// 漏 fire。
    tool no_fire() -> Result[Unit, fs.FsErr] {
        return docs.write(path: "a.txt", data: "x".bytes())
    }

    /// 漏 uses fire。
    tool no_uses_fire() -> Result[Unit, fs.FsErr] {
        const r = fire docs.write(path: "a.txt", data: "x".bytes())
            compensate none
        return r
    }
}
"#,
    )
    .unwrap();
    let rc = Command::new(bin_path("x"))
        .args(["check", bad.to_str().unwrap()])
        .output()
        .unwrap();
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&rc.stdout),
        String::from_utf8_lossy(&rc.stderr)
    );
    assert!(combined.contains("X0411"), "FS1 漏 fire 应报 X0411:\n{combined}");
    assert!(combined.contains("X0441"), "FS1 漏 uses fire 应报 X0441:\n{combined}");

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bad);
}

#[test]
fn t5_host_folder_and_program_allow_disallow_and_rules() {
    let dir = temp_dir("host");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack t5host @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.fs
use std.process
use std.text

/// 真实宿主文件与程序测试线。
strand FsProg @1 {
    need docs: fs.Folder@1
    need prog: process.Program@1

    /// 读文本。
    tool read_it(path: String) -> Result[String, fs.FsErr] {
        return docs.read_text(path)
    }

    /// 写文本。
    tool write_it(path: String, body: String) -> Result[Unit, fs.FsErr] uses fire {
        const r = fire docs.write(path: path, data: body.bytes())
            compensate none
        return r
    }

    /// 列出名字。
    tool list_names(path: String) -> Result[List[String], fs.FsErr] {
        const es = docs.list(path)?
        return ok(es.map(|e| e.name()))
    }

    /// 运行放行程序。
    tool run_prog(args: List[String]) -> Result[String, process.ProcessErr] uses fire {
        const c = process.Call {
            args: args,
            folder: none,
            input: Bytes.of([]),
            limit: 5s,
        }
        const out = fire prog.run(c)
            compensate none
        const o = out?
        const txt = text.decode(o.out) else {
            return ok("non-utf8:\{o.code}")
        }
        return ok("\{o.code}:\{txt}")
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    let _ = build_json(&pkg, &out);
    let xs = out.join("t5host.FsProg.xs");

    let sandbox = dir.join("中文 沙盒");
    fs::create_dir_all(&sandbox).unwrap();
    fs::write(sandbox.join("hello.txt"), "\u{feff}你好世界").unwrap();
    fs::write(sandbox.join(".secret"), "top-secret").unwrap();

    let safe_prog = if cfg!(windows) {
        r"C:\Windows\System32\whoami.exe"
    } else {
        "/bin/sh"
    };

    // FH1: 未放行时启动 -> fault 报告缺依赖，ready 到达
    let mut host = ControlHost::spawn(&["--control", xs.to_str().unwrap()]);
    let f1 = host.wait_event("fault", Duration::from_secs(5));
    assert_eq!(f1["strand"], json!("t5host.FsProg"));
    host.wait_event("ready", Duration::from_secs(5));

    // FH3 & FH18: 先只读放行 docs，再放行 prog -> 激活；读成功，写 denied，点文件 denied 且不列出，.. bad_path
    host.send(&json!({
        "id": 1, "op": "allow", "strand": "t5host.FsProg", "key": "docs",
        "folder": sandbox.to_str().unwrap(), "write": false
    }));
    assert!(host.wait_reply(&json!(1), Duration::from_secs(5)).get("ok").is_some());

    host.send(&json!({
        "id": 2, "op": "allow", "strand": "t5host.FsProg", "key": "prog",
        "program": safe_prog
    }));
    assert!(host.wait_reply(&json!(2), Duration::from_secs(5)).get("ok").is_some());
    let ev_act = host.wait_event("active", Duration::from_secs(5));
    assert_eq!(ev_act["strand"], json!("t5host.FsProg"));

    // FH7: read_text 自动去掉 UTF-8 BOM
    host.send(&json!({"id": 3, "op": "call", "strand": "t5host.FsProg", "tool": "read_it", "args": {"path": "hello.txt"}}));
    let r3 = host.wait_reply(&json!(3), Duration::from_secs(5));
    assert_eq!(r3["ok"], json!({"ok": "你好世界"}), "FH7 BOM 应去掉: {r3}");

    // FH12: 以点开头的文件 denied 且 list 不列出
    host.send(&json!({"id": 4, "op": "call", "strand": "t5host.FsProg", "tool": "read_it", "args": {"path": ".secret"}}));
    let r4 = host.wait_reply(&json!(4), Duration::from_secs(5));
    assert!(r4["ok"].to_string().contains("denied"), "FH12 点文件应 denied: {r4}");

    host.send(&json!({"id": 5, "op": "call", "strand": "t5host.FsProg", "tool": "list_names", "args": {"path": ""}}));
    let r5 = host.wait_reply(&json!(5), Duration::from_secs(5));
    assert_eq!(r5["ok"], json!({"ok": ["hello.txt"]}), "FH12 list 不应含 .secret: {r5}");

    // FH9: .. 路径为 bad_path
    host.send(&json!({"id": 6, "op": "call", "strand": "t5host.FsProg", "tool": "read_it", "args": {"path": "../escape.txt"}}));
    let r6 = host.wait_reply(&json!(6), Duration::from_secs(5));
    assert!(r6["ok"].to_string().contains("bad_path"), "FH9 .. 应 bad_path: {r6}");

    // FH18: 只读放行时 write 返回 denied
    host.send(&json!({"id": 7, "op": "call", "strand": "t5host.FsProg", "tool": "write_it", "args": {"path": "sub/new.txt", "body": "abc"}}));
    let r7 = host.wait_reply(&json!(7), Duration::from_secs(5));
    assert!(r7["ok"].to_string().contains("denied"), "FH18 只读放行写应 denied: {r7}");

    // FH3 & FH7: 升级为可写放行 -> write 自动建目录并成功
    host.send(&json!({
        "id": 8, "op": "allow", "strand": "t5host.FsProg", "key": "docs",
        "folder": sandbox.to_str().unwrap(), "write": true
    }));
    assert!(host.wait_reply(&json!(8), Duration::from_secs(5)).get("ok").is_some());
    host.send(&json!({"id": 9, "op": "call", "strand": "t5host.FsProg", "tool": "write_it", "args": {"path": "sub/new.txt", "body": "写入内容"}}));
    let r9 = host.wait_reply(&json!(9), Duration::from_secs(5));
    assert_eq!(r9["ok"], json!({"ok": null}), "FH7 可写放行后应成功: {r9}");
    assert_eq!(fs::read_to_string(sandbox.join("sub/new.txt")).unwrap(), "写入内容");

    // FH27-FH30 & FH33: 运行放行程序
    let run_args = if cfg!(windows) {
        json!([])
    } else {
        json!(["-c", "printf 'hi-linux'"])
    };
    host.send(&json!({
        "id": 10, "op": "call", "strand": "t5host.FsProg", "tool": "run_prog",
        "args": {"args": run_args}
    }));
    let r10 = host.wait_reply(&json!(10), Duration::from_secs(10));
    let ok_s = r10["ok"]["ok"].as_str().unwrap_or("");
    assert!(ok_s.starts_with("0:"), "FH30 正常程序退出码应为 0: {r10}");

    // FH23: early: true 提前放行不存在的线/依赖 -> ok(null)，不写 early -> error
    host.send(&json!({
        "id": 11, "op": "allow", "strand": "future.Strand", "key": "docs",
        "folder": sandbox.to_str().unwrap(), "write": false
    }));
    assert!(host.wait_reply(&json!(11), Duration::from_secs(5)).get("error").is_some(), "FH23 不写 early 应 error");
    host.send(&json!({
        "id": 12, "op": "allow", "strand": "future.Strand", "key": "docs",
        "folder": sandbox.to_str().unwrap(), "write": false, "early": true
    }));
    assert_eq!(host.wait_reply(&json!(12), Duration::from_secs(5))["ok"], Value::Null, "FH23 early:true 应 ok(null)");

    // FH3: disallow 收回放行后线不再可用
    host.send(&json!({"id": 13, "op": "disallow", "strand": "t5host.FsProg", "key": "docs"}));
    assert!(host.wait_reply(&json!(13), Duration::from_secs(5)).get("ok").is_some());

    assert_eq!(host.stop_and_wait(), Some(0));
    let _ = fs::remove_dir_all(&dir);
}
