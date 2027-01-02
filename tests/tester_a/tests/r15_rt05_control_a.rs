//! R15 rt-05 验收测试（tester_a）：
//! --control 缓存工具绑定失效验证（换签名热替换、故障后立即感知不活跃、首次 8 笔并发请求）。

use serde_json::{json, Value as JsonValue};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn bin_path(name: &str) -> PathBuf {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    if let Ok(dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(dir).join("debug").join(format!("{name}{suffix}"));
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(format!("{name}{suffix}"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("x_r15_rt05_{tag}_{pid}_{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_x(src: &Path, out: &Path) {
    let res = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build failed for {}:\nstdout={}\nstderr={}",
        src.display(),
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

struct ControlHost {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<String>,
    err_rx: Receiver<String>,
    stderr_lines: Vec<String>,
}

impl ControlHost {
    fn spawn(args: &[&str]) -> Self {
        let mut child = Command::new(bin_path("xhost"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        let (etx, err_rx) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                let _ = etx.send(line);
            }
        });
        Self { child, stdin, rx, err_rx, stderr_lines: Vec::new() }
    }

    fn drain_stderr(&mut self) {
        while let Ok(line) = self.err_rx.try_recv() {
            self.stderr_lines.push(line);
        }
    }

    fn send(&mut self, msg: &JsonValue) {
        let line = serde_json::to_string(msg).unwrap();
        let s = self.stdin.as_mut().unwrap();
        writeln!(s, "{line}").unwrap();
        s.flush().unwrap();
    }

    fn wait_event(&mut self, event: &str, timeout: Duration) -> JsonValue {
        let deadline = Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            let line = self.rx.recv_timeout(rem).unwrap_or_else(|e| {
                self.drain_stderr();
                panic!("timeout waiting event `{event}`: {e}; stderr={:?}", self.stderr_lines)
            });
            if let Ok(v) = serde_json::from_str::<JsonValue>(&line) {
                if v.get("event").and_then(|e| e.as_str()) == Some(event) {
                    return v;
                }
            }
        }
    }

    fn wait_reply(&mut self, id: i64, timeout: Duration) -> JsonValue {
        let deadline = Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            let line = self.rx.recv_timeout(rem).unwrap_or_else(|e| {
                self.drain_stderr();
                panic!("timeout waiting reply id={id}: {e}; stderr={:?}", self.stderr_lines)
            });
            if let Ok(v) = serde_json::from_str::<JsonValue>(&line) {
                if v.get("id").and_then(|x| x.as_i64()) == Some(id) {
                    return v;
                }
            }
        }
    }

    fn shutdown(mut self) -> (Option<i32>, String) {
        drop(self.stdin.take());
        let status = self.child.wait().unwrap();
        thread::sleep(Duration::from_millis(30));
        self.drain_stderr();
        (status.code(), self.stderr_lines.join("\n"))
    }
}

#[test]
fn r15_rt05_control_cached_bind_invalidation_and_concurrency() {
    let dir = temp_dir("ctrl");

    let v1_x = dir.join("v1").join("tiny.x");
    let v2_x = dir.join("v2").join("tiny.x");
    fs::create_dir_all(v1_x.parent().unwrap()).unwrap();
    fs::create_dir_all(v2_x.parent().unwrap()).unwrap();

    fs::write(
        &v1_x,
        r#"/// 初始签名版本（n: I64）。
strand Main @1 {
    /// 返回 n + 100；若 n == 0 则除零断线。
    tool tiny(n: I64) -> I64 {
        if n == 0 {
            return 1 / n
        }
        return n + 100
    }
}
"#,
    )
    .unwrap();
    fs::write(
        &v2_x,
        r#"/// 替换后签名版本（s: String）。
strand Main @1 {
    /// 回传字符串并可触发除零。
    tool tiny(s: String) -> String {
        if s == "boom" {
            const z = 0
            const bad = 1 / z
            return "\{bad}"
        }
        return "v2:\{s}"
    }
}
"#,
    )
    .unwrap();

    let v1_out = dir.join("v1_out");
    let v2_out = dir.join("v2_out");
    build_x(&v1_x, &v1_out);
    build_x(&v2_x, &v2_out);
    let v1_xs = v1_out.join("tiny.Main.xs");
    let v2_xs = v2_out.join("tiny.Main.xs");

    let mut host = ControlHost::spawn(&["--control", v1_xs.to_str().unwrap()]);
    host.wait_event("ready", Duration::from_secs(5));

    // A12: 首次调用连续发 8 笔并发请求（不等待第一笔返回），均应返回正确结果
    for i in 1..=8i64 {
        host.send(&json!({"id": i, "op": "call", "strand": "tiny.Main", "tool": "tiny", "args": {"n": i}}));
    }
    let mut got = BTreeMap::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while got.len() < 8 {
        let rem = deadline.saturating_duration_since(Instant::now());
        let line = host.rx.recv_timeout(rem).expect("rt-05 A12 并发请求超时");
        if let Ok(v) = serde_json::from_str::<JsonValue>(&line) {
            if let Some(id) = v.get("id").and_then(|x| x.as_i64()) {
                got.insert(id, v["ok"].as_i64().unwrap_or(-1));
            }
        }
    }
    for i in 1..=8i64 {
        assert_eq!(got.get(&i), Some(&(i + 100)), "rt-05 A12 并发请求 {i} 返回不对: {got:?}");
    }

    // A11a: replace 换成签名不同的 v2 后，缓存绑定必须失效：旧参数 n 被拒，新参数 s 返回 "v2:hello"
    host.send(&json!({"id": 20, "op": "replace", "images": [v2_xs.to_str().unwrap()]}));
    let r_rep = host.wait_reply(20, Duration::from_secs(5));
    assert!(r_rep.get("ok").is_some(), "rt-05 A11 replace 失败: {r_rep}");

    host.send(&json!({"id": 21, "op": "tools"}));
    let r_tools = host.wait_reply(21, Duration::from_secs(5));
    assert!(
        r_tools.to_string().contains("\"s\""),
        "rt-05 A11 replace 后 tools 说明应更新为新签名 s: {r_tools}"
    );

    host.send(&json!({"id": 22, "op": "call", "strand": "tiny.Main", "tool": "tiny", "args": {"n": 1}}));
    let r_old_sig = host.wait_reply(22, Duration::from_secs(5));
    assert!(
        r_old_sig.get("error").is_some() && r_old_sig.to_string().contains("missing field s"),
        "rt-05 A11 replace 后旧参数应报 missing field s: {r_old_sig}"
    );

    host.send(&json!({"id": 23, "op": "call", "strand": "tiny.Main", "tool": "tiny", "args": {"s": "hello"}}));
    let r_new_sig = host.wait_reply(23, Duration::from_secs(5));
    assert_eq!(r_new_sig["ok"], json!("v2:hello"), "rt-05 A11 新签名调用不对: {r_new_sig}");

    // A11b: 线除零断线后马上再调，不得继续使用旧缓存绑定，应报 is not active
    host.send(&json!({"id": 24, "op": "call", "strand": "tiny.Main", "tool": "tiny", "args": {"s": "boom"}}));
    let r_boom = host.wait_reply(24, Duration::from_secs(5));
    assert!(r_boom.get("error").is_some(), "rt-05 A11 boom 应断线失败: {r_boom}");

    host.send(&json!({"id": 25, "op": "call", "strand": "tiny.Main", "tool": "tiny", "args": {"s": "after"}}));
    let r_dead = host.wait_reply(25, Duration::from_secs(5));
    assert!(
        r_dead.get("error").is_some() && r_dead.to_string().contains("is not active"),
        "rt-05 A11 断线后再调应报 is not active: {r_dead}"
    );

    let (ec, _) = host.shutdown();
    assert_eq!(ec, Some(0));

    let _ = fs::remove_dir_all(&dir);
}
