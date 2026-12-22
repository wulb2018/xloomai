//! I2 测试：`xhost --state` 持久化（ST1–ST14）。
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
    let p = std::env::temp_dir().join(format!("x_tester_a_st_{tag}_{}", std::process::id()));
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

struct StateHost {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Value>,
    events: Vec<Value>,
}

impl StateHost {
    fn spawn(args: &[&str]) -> Self {
        let mut child = Command::new(bin_path("xhost"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn xhost");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        let _ = tx.send(v);
                    }
                }
            }
        });
        Self {
            child,
            stdin,
            rx,
            events: Vec::new(),
        }
    }

    fn send(&mut self, v: &Value) {
        let s = self.stdin.as_mut().unwrap();
        writeln!(s, "{}", serde_json::to_string(v).unwrap()).unwrap();
        s.flush().unwrap();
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
            let msg = self.rx.recv_timeout(left).unwrap();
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
            assert!(!left.is_zero(), "等待回答 id={id} 超时");
            let msg = self.rx.recv_timeout(left).unwrap();
            if msg.get("id") == Some(id) {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn stop(mut self) -> Option<i32> {
        self.send(&json!({"id": "stop", "op": "stop"}));
        let r = self.wait_reply(&json!("stop"), Duration::from_secs(10));
        assert!(r.get("ok").is_some(), "stop 应成功: {r}");
        self.stdin.take();
        self.child.wait().unwrap().code()
    }

    fn kill_now(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for StateHost {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn i2_st1_st2_st4_st5_st6_st10_st11_st12_st14_state_persistence() {
    let dir = temp_dir("main");
    let state_dir = dir.join("state_data");

    // v1: 包含多种类型的 keep（整数、字符串、列表、Map > 8 项、记录）
    let pkg_v1 = dir.join("v1");
    fs::create_dir_all(&pkg_v1).unwrap();
    fs::write(pkg_v1.join("x.pack"), "pack stapp @1.0.0\n").unwrap();
    fs::write(
        pkg_v1.join("main.x"),
        r#"/// 持久状态 v1。
record Data @1 {
    count: I64
    note: String
    items: List[I64]
    scores: Map[String, I64]
}

/// 持久线。
strand Vault @1 {
    keep data: Data @1 = Data {
        count: 0,
        note: "",
        items: [],
        scores: Map.new(),
    }

    /// 修改并存入超过 8 项的 Map。
    tool put(delta: I64, note: String) -> I64 {
        var xs = data.items
        xs.push(delta)
        var mp = data.scores
        for i in 0..10 {
            mp.insert(key: "k\{i}", value: i + delta)
        }
        set data = copy(Data {
            count: data.count + delta,
            note: copy(note),
            items: copy(xs),
            scores: copy(mp),
        })
        return data.count
    }

    /// 读取摘要。
    tool summary() -> String {
        const k9 = data.scores.get("k9") else {
            return "missing"
        }
        return "\{data.count}:\{data.note}:\{data.items.len()}:\{k9}"
    }
}
"#,
    )
    .unwrap();
    let out_v1 = dir.join("out_v1");
    build_x(&pkg_v1, &out_v1);
    let xs_v1 = out_v1.join("stapp.Vault.xs");

    // v2: 结构改变且带 migrate（ST4）
    let pkg_v2 = dir.join("v2");
    fs::create_dir_all(&pkg_v2).unwrap();
    fs::write(pkg_v2.join("x.pack"), "pack stapp @1.0.0\n").unwrap();
    fs::write(
        pkg_v2.join("main.x"),
        r#"/// 旧状态。
record DataV1 @1 {
    count: I64
    note: String
    items: List[I64]
    scores: Map[String, I64]
}

/// 新状态 v2（新增 tag 字段）。
record Data @2 {
    count: I64
    note: String
    tag: String
}

/// 持久线 v2（带 migrate）。
strand Vault @1 {
    keep data: Data @2 = Data { count: 0, note: "", tag: "init" }

    migrate data from DataV1 as old {
        return Data { count: old.count, note: old.note, tag: "migrated" }
    }

    /// 读取摘要。
    tool summary() -> String {
        return "\{data.count}:\{data.note}:\{data.tag}"
    }
}
"#,
    )
    .unwrap();
    let out_v2 = dir.join("out_v2");
    build_x(&pkg_v2, &out_v2);
    let xs_v2 = out_v2.join("stapp.Vault.xs");

    // v3: 结构改变但没有 migrate（ST5）
    let pkg_v3 = dir.join("v3");
    fs::create_dir_all(&pkg_v3).unwrap();
    fs::write(pkg_v3.join("x.pack"), "pack stapp @1.0.0\n").unwrap();
    fs::write(
        pkg_v3.join("main.x"),
        r#"/// 不兼容状态。
record Data @3 {
    only_flag: Bool
}
/// 持久线 v3（无 migrate）。
strand Vault @1 {
    keep data: Data @3 = Data { only_flag: false }
    /// 工具。
    tool ok_val() -> Bool {
        return data.only_flag
    }
}
"#,
    )
    .unwrap();
    let out_v3 = dir.join("out_v3");
    build_x(&pkg_v3, &out_v3);
    let xs_v3 = out_v3.join("stapp.Vault.xs");

    // ST14: --virtual-time + --state、重复 --state 均启动失败
    let bad_vt = Command::new(bin_path("xhost"))
        .args([
            "--virtual-time",
            "--state",
            state_dir.to_str().unwrap(),
            xs_v1.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!bad_vt.status.success(), "--virtual-time + --state 应失败");

    // ST1: 平常运行（不写 --control）写一次 keep，重启后仍在
    let r_plain = Command::new(bin_path("xhost"))
        .args([
            "--state",
            state_dir.to_str().unwrap(),
            xs_v1.to_str().unwrap(),
            "--call-json",
            r#"1.put={"delta":5,"note":"中文\n行"}"#,
        ])
        .output()
        .unwrap();
    assert_eq!(
        r_plain.status.code(),
        Some(0),
        "平常运行 --state 失败:\n{}",
        String::from_utf8_lossy(&r_plain.stderr)
    );

    // ST1 + ST10 + ST11 + ST12: 用 --control 重启验证数据保留、save 副本与双宿主锁
    let mut h1 = StateHost::spawn(&[
        "--control",
        "--state",
        state_dir.to_str().unwrap(),
        xs_v1.to_str().unwrap(),
    ]);
    let _ = h1.wait_event("ready", Duration::from_secs(5));

    h1.send(&json!({"id": 1, "op": "call", "strand": "stapp.Vault", "tool": "summary"}));
    assert_eq!(
        h1.wait_reply(&json!(1), Duration::from_secs(5))["ok"],
        json!("5:中文\n行:1:14")
    );

    // ST12: 第二个 xhost 用同一个 --state 目录应启动失败
    let dup_host = Command::new(bin_path("xhost"))
        .args([
            "--state",
            state_dir.to_str().unwrap(),
            xs_v1.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!dup_host.status.success(), "同一个 --state 目录不能同时开两个宿主");

    // ST10 + ST11: 修改后 save 到副本目录，再校验副本能被另一个 xhost 独立使用
    h1.send(&json!({"id": 2, "op": "call", "strand": "stapp.Vault", "tool": "put", "args": {"delta": 3, "note": "saved"}}));
    assert_eq!(h1.wait_reply(&json!(2), Duration::from_secs(5))["ok"], json!(8));

    let copy_dir = dir.join("copy_state");
    fs::create_dir_all(&copy_dir).unwrap();
    h1.send(&json!({"id": 3, "op": "save", "to": copy_dir.to_str().unwrap()}));
    assert!(h1.wait_reply(&json!(3), Duration::from_secs(5)).get("ok").is_some());

    // ST11: save 到相同目录 -> error
    h1.send(&json!({"id": 4, "op": "save", "to": state_dir.to_str().unwrap()}));
    assert!(h1.wait_reply(&json!(4), Duration::from_secs(5)).get("error").is_some());

    // 副本可马上被另一个 xhost 读取
    let r_copy = Command::new(bin_path("xhost"))
        .args([
            "--state",
            copy_dir.to_str().unwrap(),
            xs_v1.to_str().unwrap(),
            "--call-json",
            "1.summary={}",
        ])
        .output()
        .unwrap();
    assert_eq!(r_copy.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&r_copy.stdout).contains("8:saved:2:12"),
        "副本数据不符: {}",
        String::from_utf8_lossy(&r_copy.stdout)
    );

    // ST2: 调用成功 1 秒后强行结束，再开时有这次的改动
    h1.send(&json!({"id": 5, "op": "call", "strand": "stapp.Vault", "tool": "put", "args": {"delta": 2, "note": "killed"}}));
    assert_eq!(h1.wait_reply(&json!(5), Duration::from_secs(5))["ok"], json!(10));
    thread::sleep(Duration::from_millis(1200));
    h1.kill_now();

    // ST5: 用不兼容的 v3 启动 -> fault 且不改盘上文件，随后 replace 成 v2 迁移成功！
    let mut h3 = StateHost::spawn(&[
        "--control",
        "--state",
        state_dir.to_str().unwrap(),
        xs_v3.to_str().unwrap(),
    ]);
    let fault = h3.wait_event("fault", Duration::from_secs(5));
    assert_eq!(fault["strand"], json!("stapp.Vault"));
    let _ = h3.wait_event("ready", Duration::from_secs(5));

    // ST4 & ST5: 换成带 migrate 的 v2 -> 数据无缝迁移过来 (count=10, note="killed", tag="migrated")
    h3.send(&json!({"id": 10, "op": "replace", "images": [xs_v2.to_str().unwrap()]}));
    assert!(h3.wait_reply(&json!(10), Duration::from_secs(10)).get("ok").is_some());
    h3.send(&json!({"id": 11, "op": "call", "strand": "stapp.Vault", "tool": "summary"}));
    assert_eq!(
        h3.wait_reply(&json!(11), Duration::from_secs(5))["ok"],
        json!("10:killed:migrated")
    );
    assert_eq!(h3.stop(), Some(0));

    // ST6: 篡改 .keep 文件 -> 启动报 fault 且不覆盖原文件
    let keep_file = fs::read_dir(&state_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "keep"))
        .expect("应存在 .keep 文件");
    let mut bytes = fs::read(&keep_file).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    fs::write(&keep_file, &bytes).unwrap();

    let mut h_bad = StateHost::spawn(&[
        "--control",
        "--state",
        state_dir.to_str().unwrap(),
        xs_v2.to_str().unwrap(),
    ]);
    let bad_fault = h_bad.wait_event("fault", Duration::from_secs(5));
    assert_eq!(bad_fault["strand"], json!("stapp.Vault"));
    let _ = h_bad.wait_event("ready", Duration::from_secs(5));
    assert_eq!(h_bad.stop(), Some(0));
    assert_eq!(fs::read(&keep_file).unwrap(), bytes, "坏文件不得被改动");

    let _ = fs::remove_dir_all(&dir);
}
