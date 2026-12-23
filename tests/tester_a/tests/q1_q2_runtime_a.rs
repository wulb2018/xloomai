//! Q1（循环停得下来 LP1–LP5, LP11）与 Q2（源码位置 SP1–SP4, PL1–PL8）测试。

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
        "x_tester_a_q1q2_{tag}_{}_{n}",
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
    assert!(p.exists(), "未找到 {name} 可执行文件: {:?}", p);
    p
}

fn build_x(src: &Path, out: &Path, extra: &[&str]) {
    let mut cmd = Command::new(bin_path("x"));
    cmd.arg("build").arg(src).arg("--out").arg(out);
    for a in extra {
        cmd.arg(a);
    }
    let r = cmd.output().expect("run x build");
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
        let stdin = self.stdin.as_mut().expect("stdin closed");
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

#[test]
fn q1_lp1_lp2_lp3_lp4_lp5_lp11_loops_stop_and_cancel() {
    let dir = temp_dir("q1");
    let pkg = dir.join("v1");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack q1app @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 死循环与预算测试线。
strand Looper @1 {
    keep count: I64 @1 = 0

    act inc(by: I64) {
        forward {
            set count = count + by
        }
        backward {
            set count = count - by
        }
    }

    /// 死循环前先做一次 do。
    tool spin_after_inc() -> I64 {
        do inc(by: 10)
        var i: I64 = 0
        while i >= 0 {
            set i = (i + 1) % 1000
        }
        return i
    }

    /// 读取 count。
    tool get_count() -> I64 {
        return count
    }

    fn spin_with_inc() -> Result[I64, String] uses pay {
        do inc(by: 50)
        var i: I64 = 0
        while i >= 0 {
            set i = (i + 1) % 1000
        }
        return ok(i)
    }

    /// LP3: pay within 150ms 里死循环，只撤销内部 do。
    tool pay_spin() -> String uses pay {
        do inc(by: 100)
        const r = pay spin_with_inc() within 150ms
        return match r {
            ok(_) => "unexpected_ok"
            err(_) => "over_budget:\{count}"
        }
    }

    /// LP4: together 一项死循环，另一项很快出错。
    tool together_spin_and_fail() -> Result[I64, String] {
        const res = together {
            a: spin_helper()?
            b: quick_err()?
        }
        return ok(res.a + res.b)
    }

    /// LP11: 正常循环（break / continue / 嵌套 / 提前返回）。
    tool normal_loops(limit: I64) -> I64 {
        var total: I64 = 0
        for i in 0..limit {
            if i == 3 {
                continue
            }
            if i == 8 {
                break
            }
            for j in 0..3 {
                set total = total + (i * 10) + j
            }
        }
        return total
    }
}

fn spin_helper() -> Result[I64, String] {
    var i: I64 = 0
    while i >= 0 {
        set i = (i + 1) % 1000
    }
    return ok(i)
}

fn quick_err() -> Result[I64, String] {
    wait(30ms)
    return err("boom")
}
"#,
    )
    .unwrap();
    let out_v1 = dir.join("out_v1");
    build_x(&pkg, &out_v1, &[]);
    let xs_v1 = out_v1.join("q1app.Looper.xs");

    // v2 for LP5 replace
    let pkg_v2 = dir.join("v2");
    fs::create_dir_all(&pkg_v2).unwrap();
    fs::write(pkg_v2.join("x.pack"), "pack q1app @1.0.0\n").unwrap();
    fs::write(
        pkg_v2.join("main.x"),
        r#"/// v2 线。
strand Looper @1 {
    keep count: I64 @1 = 0
    /// 读取版本和 count。
    tool get_count() -> I64 {
        return count + 9000
    }
}
"#,
    )
    .unwrap();
    let out_v2 = dir.join("out_v2");
    build_x(&pkg_v2, &out_v2, &[]);
    let xs_v2 = out_v2.join("q1app.Looper.xs");

    let mut host = ControlHost::spawn(&["--control", xs_v1.to_str().unwrap()]);
    host.wait_event("active", Duration::from_secs(5));
    host.wait_event("ready", Duration::from_secs(5));

    // LP11: 正常循环结果不变
    host.send(&json!({"id": 1, "op": "call", "strand": "q1app.Looper", "tool": "normal_loops", "args": {"limit": 20}}));
    let r1 = host.wait_reply(&json!(1), Duration::from_secs(5));
    // i in {0,1,2,4,5,6,7} (sum=25), each has j=0,1,2 => 3*i*10 + 3 => 30*25 + 7*3 = 750 + 21 = 771
    assert_eq!(r1["ok"], json!(771), "LP11 正常循环结果错误: {r1}");

    // LP2: limit_ms 取消死循环并撤销 do；非法 limit_ms 拒绝
    for bad in [json!(0), json!(-5), json!(1.5), json!("abc")] {
        host.send(&json!({"id": "bad_lim", "op": "call", "strand": "q1app.Looper", "tool": "get_count", "limit_ms": bad}));
        let rb = host.wait_reply(&json!("bad_lim"), Duration::from_secs(5));
        assert!(rb.get("error").is_some(), "非法 limit_ms={bad} 应返回 error: {rb}");
    }

    let t0 = Instant::now();
    host.send(&json!({"id": 2, "op": "call", "strand": "q1app.Looper", "tool": "spin_after_inc", "limit_ms": 150}));
    let r2 = host.wait_reply(&json!(2), Duration::from_secs(5));
    assert!(
        r2.get("error").is_some(),
        "LP2 超过 limit_ms 应取消并返回 error: {r2}"
    );
    assert!(t0.elapsed() < Duration::from_secs(3), "LP2 取消太慢: {:?}", t0.elapsed());

    host.send(&json!({"id": 3, "op": "call", "strand": "q1app.Looper", "tool": "get_count"}));
    assert_eq!(
        host.wait_reply(&json!(3), Duration::from_secs(5))["ok"],
        json!(0),
        "LP2 取消后 do inc(10) 必须已撤销"
    );

    // LP3: pay within 150ms 死循环返回 OverBudget，只撤销内部 50，外部 100 保留
    host.send(&json!({"id": 4, "op": "call", "strand": "q1app.Looper", "tool": "pay_spin"}));
    let r4 = host.wait_reply(&json!(4), Duration::from_secs(5));
    assert_eq!(r4["ok"], json!("over_budget:100"), "LP3 预算回滚结果错误: {r4}");

    // LP4: together 一项死循环一项出错很快返回
    let t4 = Instant::now();
    host.send(&json!({"id": 5, "op": "call", "strand": "q1app.Looper", "tool": "together_spin_and_fail"}));
    let r5 = host.wait_reply(&json!(5), Duration::from_secs(5));
    assert_eq!(r5["ok"], json!({"err": "boom"}), "LP4 together 结果错误: {r5}");
    assert!(t4.elapsed() < Duration::from_secs(2), "LP4 不应等待死循环: {:?}", t4.elapsed());

    // LP1: 工具死循环时 stop 能在 2 秒内停下且退出码 0
    host.send(&json!({"id": 6, "op": "call", "strand": "q1app.Looper", "tool": "spin_after_inc"}));
    thread::sleep(Duration::from_millis(80));
    let t_stop = Instant::now();
    let code = host.stop_and_wait();
    assert_eq!(code, Some(0), "LP1 stop 退出码应为 0");
    assert!(t_stop.elapsed() < Duration::from_secs(3), "LP1 stop 停下太慢: {:?}", t_stop.elapsed());

    // LP5: 正在死循环时 replace 马上换好
    let mut host2 = ControlHost::spawn(&["--control", xs_v1.to_str().unwrap()]);
    host2.wait_event("active", Duration::from_secs(5));
    host2.wait_event("ready", Duration::from_secs(5));
    host2.send(&json!({"id": 10, "op": "call", "strand": "q1app.Looper", "tool": "spin_after_inc"}));
    thread::sleep(Duration::from_millis(80));
    host2.send(&json!({"id": 11, "op": "replace", "images": [xs_v2.to_str().unwrap()]}));
    let r11 = host2.wait_reply(&json!(11), Duration::from_secs(5));
    assert!(r11.get("ok").is_some(), "LP5 replace 应成功: {r11}");
    host2.send(&json!({"id": 12, "op": "call", "strand": "q1app.Looper", "tool": "get_count"}));
    let r12 = host2.wait_reply(&json!(12), Duration::from_secs(5));
    assert_eq!(r12["ok"], json!(9000), "LP5 替换后新版应生效: {r12}");
    assert_eq!(host2.stop_and_wait(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn q2_sp1_to_sp4_pl1_to_pl8_source_places_in_xir_and_faults() {
    let dir = temp_dir("q2");
    let pkg = dir.join("app");
    fs::create_dir_all(pkg.join("sub")).unwrap();
    fs::write(pkg.join("x.pack"), "pack q2app @1.0.0\n").unwrap();
    fs::write(
        pkg.join("sub/helper.x"),
        r#"/// 辅助失败函数。
pub fn fail_here() -> I64 {
    fail("helper boom")
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use q2app.sub

/// 位置测试线。
strand Faults @1 {
    /// 除以零（第 7 行）。
    tool div_zero(b: I64) -> I64 {
        return 10 / b
    }

    /// 下标越界（第 13 行）。
    tool bad_index(i: I64) -> I64 {
        const xs: List[I64] = [1, 2]
        return xs[i]
    }

    /// 溢出（第 18 行）。
    tool overflow(a: I8) -> I8 {
        return a + 100
    }

    /// 调子目录函数断线（helper.x 第 3 行）。
    tool call_sub() -> I64 {
        return sub.fail_here()
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("fault_test.x"),
        r#"test "fault shows line" {
    const h = weave Faults
    const v = h.div_zero(b: 0)
    expect v == 0
}
"#,
    )
    .unwrap();

    // SP1/SP2/SP4: x lower (0.2) 带 at 和 source；--xir 0.1 不带
    let xir02 = dir.join("xir02");
    let r = Command::new(bin_path("x"))
        .args(["lower", pkg.to_str().unwrap(), "--out", xir02.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x lower 0.2 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let xir_txt = fs::read_to_string(xir02.join("q2app.Faults.xir")).unwrap();
    assert!(xir_txt.contains("at "), "SP1: XIR 0.2 应包含 at 位置:\n{xir_txt}");
    assert!(xir_txt.contains("main.x") && xir_txt.contains("sub/helper.x"), "SP2: XIR 0.2 应包含文件名:\n{xir_txt}");

    let xir01 = dir.join("xir01");
    let r01 = Command::new(bin_path("x"))
        .args(["lower", "--xir", "0.1", pkg.to_str().unwrap(), "--out", xir01.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r01.status.code(), Some(0));
    let xir01_txt = fs::read_to_string(xir01.join("q2app.Faults.xir")).unwrap();
    assert!(!xir01_txt.contains("\n  at ") && !xir01_txt.contains("source "), "SP4: XIR 0.1 不应包含位置信息");

    // PL1/PL2/PL3/PL6: --control 断线报告 file:line： 与 at
    let out = dir.join("out");
    build_x(&pkg, &out, &[]);
    let xs = out.join("q2app.Faults.xs");

    let cases = [
        ("div_zero", json!({"b": 0}), "main.x:7"),
        ("bad_index", json!({"i": 9}), "main.x:13"),
        ("overflow", json!({"a": 100}), "main.x:18"),
        ("call_sub", json!({}), "sub/helper.x:3"),
    ];
    for (tool, args, expected_loc) in cases {
        let mut host = ControlHost::spawn(&["--control", xs.to_str().unwrap()]);
        host.wait_event("active", Duration::from_secs(5));
        host.wait_event("ready", Duration::from_secs(5));
        host.send(&json!({"id": 1, "op": "call", "strand": "q2app.Faults", "tool": tool, "args": args}));
        let reply = host.wait_reply(&json!(1), Duration::from_secs(5));
        let err_msg = reply["error"].as_str().unwrap_or("");
        assert!(
            err_msg.contains(expected_loc),
            "PL1/PL3: {tool} 报错应含 {expected_loc}，实际: {reply}"
        );
        assert!(
            !err_msg.contains("./main.x") && !err_msg.contains("./sub/"),
            "PL6: 原因文字不应含 ./ 前缀: {err_msg}"
        );
        let fault = host.wait_event("fault", Duration::from_secs(5));
        assert!(
            fault.get("at").is_some() && !fault["at"].is_null(),
            "PL1: fault 事件应带 at 字段: {fault}"
        );
        assert_eq!(host.stop_and_wait(), Some(0));
    }

    // PL7: x test 失败原因带文件和行号
    let tr = Command::new(bin_path("x"))
        .args(["test", pkg.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(tr.status.code(), Some(1), "fault_test 应失败");
    let tout = format!(
        "{}\n{}",
        String::from_utf8_lossy(&tr.stdout),
        String::from_utf8_lossy(&tr.stderr)
    );
    assert!(tout.contains("main.x:7"), "PL7: x test 失败应含 main.x:7:\n{tout}");

    // PL8: --xir 0.1 编译的镜像照常断线但没有 at
    let out01 = dir.join("out01");
    build_x(&pkg, &out01, &["--xir", "0.1"]);
    let xs01 = out01.join("q2app.Faults.xs");
    let mut host01 = ControlHost::spawn(&["--control", xs01.to_str().unwrap()]);
    host01.wait_event("active", Duration::from_secs(5));
    host01.wait_event("ready", Duration::from_secs(5));
    host01.send(&json!({"id": 1, "op": "call", "strand": "q2app.Faults", "tool": "div_zero", "args": {"b": 0}}));
    let r01_call = host01.wait_reply(&json!(1), Duration::from_secs(5));
    assert!(r01_call.get("error").is_some());
    let f01 = host01.wait_event("fault", Duration::from_secs(5));
    assert!(
        f01.get("at").is_none() || f01["at"].is_null(),
        "PL8: --xir 0.1 断线不应带 at: {f01}"
    );
    assert_eq!(host01.stop_and_wait(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}
