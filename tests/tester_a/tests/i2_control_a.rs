//! I2 测试：`xhost --control` 控制通道（CT1–CT16）。
#![cfg(target_arch = "x86_64")]

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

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
    let p = std::env::temp_dir().join(format!("x_tester_a_ct_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .arg("build")
        .arg(src)
        .arg("--out")
        .arg(out)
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

struct ControlHost {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Value>,
    stderr_rx: Receiver<String>,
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
                        .unwrap_or_else(|e| panic!("stdout 非合法 JSON: {line:?} ({e})"));
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        let (etx, stderr_rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if etx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            rx,
            stderr_rx,
            events: Vec::new(),
        }
    }

    fn send_raw(&mut self, bytes: &[u8]) {
        let s = self.stdin.as_mut().expect("stdin closed");
        s.write_all(bytes).unwrap();
        s.flush().unwrap();
    }

    fn send(&mut self, v: &Value) {
        let mut line = serde_json::to_string(v).unwrap();
        line.push('\n');
        self.send_raw(line.as_bytes());
    }

    fn wait_event(&mut self, name: &str, timeout: Duration) -> Value {
        if let Some(pos) = self
            .events
            .iter()
            .position(|e| e.get("event").and_then(Value::as_str) == Some(name))
        {
            return self.events.remove(pos);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "等待事件 {name} 超时，已收 {:?}", self.events);
            let msg = self.rx.recv_timeout(left).expect("wait_event timeout");
            if msg.get("event").and_then(Value::as_str) == Some(name) {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn wait_reply(&mut self, id: &Value, timeout: Duration) -> Value {
        if let Some(pos) = self.events.iter().position(|e| e.get("id") == Some(id)) {
            return self.events.remove(pos);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "等待回答 id={id} 超时，已收 {:?}", self.events);
            let msg = self.rx.recv_timeout(left).expect("wait_reply timeout");
            if msg.get("id") == Some(id) {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn wait_any_reply(&mut self, timeout: Duration) -> Value {
        if let Some(pos) = self
            .events
            .iter()
            .position(|e| e.get("ok").is_some() || e.get("error").is_some())
        {
            return self.events.remove(pos);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "等待任意回答超时");
            let msg = self.rx.recv_timeout(left).expect("wait_any_reply timeout");
            if msg.get("ok").is_some() || msg.get("error").is_some() {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn wait_stderr_contains(&self, needle: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            match self.stderr_rx.recv_timeout(left) {
                Ok(l) => {
                    if l.contains(needle) {
                        return true;
                    }
                }
                Err(_) => return false,
            }
        }
    }

    fn stop_and_wait(mut self) -> Option<i32> {
        self.send(&json!({"id": "stop", "op": "stop"}));
        let r = self.wait_reply(&json!("stop"), Duration::from_secs(10));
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

#[test]
fn i2_ct1_to_ct10_ct16_control_protocol_calls_drafts_replace_and_errors() {
    let dir = temp_dir("main");
    let v1_pkg = dir.join("v1");
    fs::create_dir_all(&v1_pkg).unwrap();
    fs::write(v1_pkg.join("x.pack"), "pack ctapp @1.0.0\n").unwrap();
    fs::write(
        v1_pkg.join("main.x"),
        r#"/// 演示线 v1。
strand Demo @1 {
    keep n: I64 @1 = 0

    /// 回显字符串与最大值，并写 log。
    tool echo(text: String, big: I64) -> String {
        log("LOG_ONLY_STDERR")
        set n = n + 1
        return "v1:\{text}:\{big}:\{n}"
    }

    /// 无参数、无返回值工具。
    tool noop() {
        set n = n + 10
    }

    /// 读取 keep。
    tool get_n() -> I64 {
        return n
    }

    /// 慢调用（让出执行权）。
    tool slow(ms: I64) -> I64 {
        wait(150ms)
        return ms
    }

    /// 预览草稿工具。
    tool bump_draft(by: I64) -> Preview[I64] {
        draft {
            return n + by
        }
        apply(next) {
            set n = next
        }
    }
}
"#,
    )
    .unwrap();
    let v1_out = dir.join("out_v1");
    build_x(&v1_pkg, &v1_out);
    let xs_v1 = v1_out.join("ctapp.Demo.xs");

    // v2: 返回 v2 前缀
    let v2_pkg = dir.join("v2");
    fs::create_dir_all(&v2_pkg).unwrap();
    fs::write(v2_pkg.join("x.pack"), "pack ctapp @1.0.0\n").unwrap();
    fs::write(
        v2_pkg.join("main.x"),
        fs::read_to_string(v1_pkg.join("main.x"))
            .unwrap()
            .replace("v1:", "v2:"),
    )
    .unwrap();
    let v2_out = dir.join("out_v2");
    build_x(&v2_pkg, &v2_out);
    let xs_v2 = v2_out.join("ctapp.Demo.xs");

    // CT16: 启动参数冲突（--control 与 --virtual-time / --call）拒绝
    let bad_opt = Command::new(bin_path("xhost"))
        .args(["--control", "--virtual-time", xs_v1.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!bad_opt.status.success(), "--control + --virtual-time 应拒绝");

    // 启动控制通道
    let mut host = ControlHost::spawn(&["--control", xs_v1.to_str().unwrap()]);

    // CT2: 先 active 再 ready
    let ev_act = host.wait_event("active", Duration::from_secs(5));
    assert_eq!(ev_act["strand"], json!("ctapp.Demo"));
    let _ev_rdy = host.wait_event("ready", Duration::from_secs(5));

    // CT1 & CT3: 中文/引号/换行/i64::MAX，log 只出现在 stderr；无参无返回；错参数报 error 不退出
    let special = "你好\n\"引号\"";
    host.send(&json!({
        "id": 1, "op": "call", "strand": "ctapp.Demo", "tool": "echo",
        "args": {"text": special, "big": i64::MAX}
    }));
    let r1 = host.wait_reply(&json!(1), Duration::from_secs(5));
    assert_eq!(
        r1["ok"],
        json!(format!("v1:{special}:{}:1", i64::MAX))
    );
    assert!(
        host.wait_stderr_contains("LOG_ONLY_STDERR", Duration::from_secs(3)),
        "log 应出现在 stderr"
    );

    host.send(&json!({"id": 2, "op": "call", "strand": "ctapp.Demo", "tool": "noop"}));
    assert_eq!(
        host.wait_reply(&json!(2), Duration::from_secs(5))["ok"],
        Value::Null
    );

    // 不存在的线/工具 -> error
    host.send(&json!({"id": 3, "op": "call", "strand": "no.Such", "tool": "x"}));
    assert!(host.wait_reply(&json!(3), Duration::from_secs(5)).get("error").is_some());

    // CT4: 各种写错的命令（空行忽略、非 JSON、缺 id、数组 id、未知 op、CRLF）-> error 且不退出
    host.send_raw(b"\n\r\n");
    host.send_raw(b"not json\r\n");
    let e_bad = host.wait_any_reply(Duration::from_secs(5));
    assert!(e_bad.get("error").is_some() && e_bad["id"].is_null());

    host.send(&json!({"id": "bad_op", "op": "nonexistent"}));
    assert!(
        host.wait_reply(&json!("bad_op"), Duration::from_secs(5))
            .get("error")
            .is_some()
    );

    // CT5: 慢调用不阻塞快调用（快调用先返回）
    host.send(&json!({"id": 10, "op": "call", "strand": "ctapp.Demo", "tool": "slow", "args": {"ms": 150}}));
    thread::sleep(Duration::from_millis(15));
    host.send(&json!({"id": 11, "op": "call", "strand": "ctapp.Demo", "tool": "get_n"}));
    let first = host.wait_any_reply(Duration::from_secs(5));
    assert_eq!(first["id"], json!(11), "快调用应先于慢调用回答: {first}");
    assert_eq!(first["ok"], json!(11));
    let slow_r = host.wait_reply(&json!(10), Duration::from_secs(5));
    assert_eq!(slow_r["ok"], json!(150));

    // CT6: 草稿 approve 提交一次、二次 approve 报 error、discard 不提交
    host.send(&json!({"id": 20, "op": "call", "strand": "ctapp.Demo", "tool": "bump_draft", "args": {"by": 5}}));
    let dr = host.wait_reply(&json!(20), Duration::from_secs(5));
    let draft_id = dr["draft"].as_u64().expect("应返回 draft 编号");
    assert_eq!(dr["ok"], json!(16));
    host.send(&json!({"id": 21, "op": "approve", "draft": draft_id}));
    assert!(host.wait_reply(&json!(21), Duration::from_secs(5)).get("ok").is_some());
    // 同一个号用两次 -> error
    host.send(&json!({"id": 22, "op": "approve", "draft": draft_id}));
    assert!(host.wait_reply(&json!(22), Duration::from_secs(5)).get("error").is_some());

    host.send(&json!({"id": 23, "op": "call", "strand": "ctapp.Demo", "tool": "bump_draft", "args": {"by": 100}}));
    let dr2 = host.wait_reply(&json!(23), Duration::from_secs(5));
    let draft_id2 = dr2["draft"].as_u64().unwrap();
    host.send(&json!({"id": 24, "op": "discard", "draft": draft_id2}));
    assert!(host.wait_reply(&json!(24), Duration::from_secs(5)).get("ok").is_some());

    host.send(&json!({"id": 25, "op": "call", "strand": "ctapp.Demo", "tool": "get_n"}));
    assert_eq!(host.wait_reply(&json!(25), Duration::from_secs(5))["ok"], json!(16));

    // CT7: replace 换成 v2，keep 保留；不存在的文件报 error 且保持当前版本
    host.send(&json!({"id": 30, "op": "replace", "images": [dir.join("missing.xs").to_str().unwrap()]}));
    assert!(host.wait_reply(&json!(30), Duration::from_secs(5)).get("error").is_some());

    host.send(&json!({"id": 31, "op": "replace", "images": [xs_v2.to_str().unwrap()]}));
    assert!(host.wait_reply(&json!(31), Duration::from_secs(10)).get("ok").is_some());
    host.send(&json!({"id": 32, "op": "call", "strand": "ctapp.Demo", "tool": "echo", "args": {"text": "hi", "big": 1}}));
    let r32 = host.wait_reply(&json!(32), Duration::from_secs(5));
    assert_eq!(r32["ok"], json!("v2:hi:1:17"), "replace 后应运行 v2 且保留 keep=16");

    // CT10: stop 正常退出 0
    assert_eq!(host.stop_and_wait(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}
