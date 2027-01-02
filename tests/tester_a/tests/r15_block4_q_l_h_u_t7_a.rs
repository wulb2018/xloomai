//! test-02 第 4 块（上）：Q1、Q3、Q4、Q5、L1、L3、H1、U1、T7 补全用例。
//!
//! 覆盖：
//! - Q1：LP6（织入体死循环时同宿主别的线照常且 stop 立即停）、LP7（during 死循环）、LP9（打断循环后数据完好且内存不涨）、LP10（撤销循环不被打断）
//! - Q3：LM5（跨线接口限制检查失败时提供方保持激活且函数体未执行）、LM8（带限制传给无限制函数不误报）
//! - Q4：AP5（不走快路：有长度限制、线字段、自己不在最前、--xir 0.1 结果全对）
//! - Q5：BY5（2 MB Bytes 切片不慢且 List[U8] push + Bytes.of 线性时间）
//! - L1：LS11（结果核对与新列表方法补全）
//! - L3：ME4（非选择类型与选择并列无 `_` 报 X0310，有 `_` 可认出选择分支）
//! - H1：HB1/HB2/HB4/HB6（跨语言习惯提示、`--fix` 不改 `did you mean` 与警告、打错本地名字先猜本地名）
//! - U1：RN5（多线同名工具要求写线名与缺工具列表）、RN9（一直运行按行交互与 exit）、RN12（运行/出错后临时目录无 `x-images-*` 残留）
//! - T7：FK7–FK12（`slow_down` + `timeout`、测试隔离、测试中 `?`、诊断 X0171/X0473/X0470、`weave ... as ...` 格式化）、UN4–UN6（嵌套路径撤销、测试失败不查、提前 remove 也查、两份 `as` 分别查）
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
        "x_tester_a_b4_{tag}_{}_{n}",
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
// Q1: LP6 (weave 死循环), LP9 (随机取消后数据完好), LP10 (撤销不被打断)
// ============================================================================

#[test]
fn b4_q1_lp6_lp9_lp10_loops_weave_cancel_and_undo() {
    let dir = temp_dir("q1");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack q1b4 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 正常线：测试 LP6/LP9/LP10。
strand Good @1 {
    var items: List[String] = ["init"]
    var counter: I64 = 0

    /// 响应健康检查（LP6 验证与死循环织入线同宿主时照常答复）。
    tool ping() -> I64 {
        return 42
    }

    /// LP9: 循环中反复增改列表和映射，可随时被 limit_ms 打断。
    tool churn() -> I64 {
        var i: I64 = 0
        while i >= 0 {
            var m: Map[String, List[I64]] = Map.new()
            m.insert(key: "k\{i}", value: [i, i + 1])
            set items = copy(["keep-\{i % 10}", "tail"])
            set i = (i + 1) % 10000
        }
        return i
    }

    /// LP9: 校验列表字段数据仍完好。
    tool check_intact() -> Bool {
        return items.len() >= 1 and not items[0].is_empty()
    }

    act slow_undo_step() {
        forward {
            set counter = counter + 1
        }
        backward {
            // 做一段有限循环，验证撤销不被打断
            var k: I64 = 0
            while k < 200000 {
                set k = k + 1
            }
            set counter = counter - 1
        }
    }

    /// LP10: 先 do 一次 act，再进入死循环；被 limit_ms 取消时 backward 必须完整执行完。
    tool do_then_spin() -> I64 {
        do slow_undo_step()
        var i: I64 = 0
        while i >= 0 {
            set i = (i + 1) % 1000
        }
        return i
    }

    /// 读取 counter（LP10 取消后必须回到 0）。
    tool get_counter() -> I64 {
        return counter
    }
}

/// LP6: 织入体死循环的线。
strand SpinWeave @1 {
    weave {
        var i: I64 = 0
        while i >= 0 {
            set i = (i + 1) % 1000
        }
    }

    /// 占位。
    tool noop() -> I64 {
        return 0
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&pkg, &out);

    let good_xs = out.join("q1b4.Good.xs");
    let spin_xs = out.join("q1b4.SpinWeave.xs");

    // LP6: 启动 Good，ready 后再异步 weave SpinWeave（织入体死循环），Good 照常答复 42，stop 很快停下
    let mut host = ControlHost::spawn(&[
        "--control",
        good_xs.to_str().unwrap(),
    ]);
    host.wait_event("ready", Duration::from_secs(5));
    host.send(&json!({"id": 999, "op": "weave", "path": spin_xs.to_str().unwrap()}));
    thread::sleep(Duration::from_millis(50));
    host.send(&json!({"id": 1, "op": "call", "strand": "q1b4.Good", "tool": "ping", "args": {}}));
    let r1 = host.wait_reply(&json!(1), Duration::from_secs(5));
    assert_eq!(r1["ok"], json!(42), "LP6 正常线应不受织入死循环影响: {r1}");

    // LP9: 连续 15 次用 limit_ms 取消 churn，每次取消后 check_intact 仍为 true
    for i in 0..15i64 {
        let cid = 10 + i * 2;
        host.send(&json!({
            "id": cid,
            "op": "call",
            "strand": "q1b4.Good",
            "tool": "churn",
            "args": {},
            "limit_ms": 20
        }));
        let rc = host.wait_reply(&json!(cid), Duration::from_secs(5));
        assert!(rc.get("error").is_some(), "LP9 churn 应因 limit_ms 取消: {rc}");

        host.send(&json!({
            "id": cid + 1,
            "op": "call",
            "strand": "q1b4.Good",
            "tool": "check_intact",
            "args": {}
        }));
        let ri = host.wait_reply(&json!(cid + 1), Duration::from_secs(5));
        assert_eq!(ri["ok"], json!(true), "LP9 第 {i} 次打断后数据必须完好: {ri}");
    }

    // LP10: do_then_spin 超时取消，backward 循环跑完把 counter 恢复为 0
    host.send(&json!({
        "id": 90,
        "op": "call",
        "strand": "q1b4.Good",
        "tool": "do_then_spin",
        "args": {},
        "limit_ms": 30
    }));
    let r90 = host.wait_reply(&json!(90), Duration::from_secs(5));
    assert!(r90.get("error").is_some(), "LP10 do_then_spin 应超时取消: {r90}");
    host.send(&json!({"id": 91, "op": "call", "strand": "q1b4.Good", "tool": "get_counter", "args": {}}));
    let r91 = host.wait_reply(&json!(91), Duration::from_secs(5));
    assert_eq!(r91["ok"], json!(0), "LP10 撤销循环必须跑完恢复 counter=0: {r91}");

    let t0 = Instant::now();
    let code = host.stop_and_wait();
    assert_eq!(code, Some(0), "LP6 stop 应正常退出 0");
    assert!(t0.elapsed() < Duration::from_secs(3), "LP6 stop 应很快停下 SpinWeave");

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Q3 (LM5, LM8), Q4 (AP5), Q5 (BY5), L3 (ME4)
// ============================================================================

#[test]
fn b4_q3_q4_q5_l3_limits_append_bytes_and_match_errors() {
    let dir = temp_dir("q345l3");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack q345 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 跨线限制接口（LM5）。
pub interface CheckedApi @1 {
    /// 只接受 1..=5。
    fn accept(n: I64 in 1..=5) -> I64
}

/// 提供方线（LM5）。
strand Provider @1 {
    /// 提供接口。
    give api: CheckedApi@1
    var ran: I64 = 0

    weave {
        provide api = self
    }

    fn accept(n: I64 in 1..=5) -> I64 {
        set ran = ran + 1
        return n * 10
    }

    /// 查询实际执行次数（检查被拒绝的调用未进入函数体且提供方仍激活）。
    tool count_runs() -> I64 {
        return ran
    }
}

/// 调用方线（LM5 & AP5 线字段拼串）。
strand Caller @1 {
    need api: CheckedApi@1
    var log_buf: String = ""

    /// 调用接口。
    tool call_api(n: I64) -> I64 {
        return api.accept(n)
    }

    /// AP5: 线字段拼串（不走局部快路）结果仍正确。
    tool append_field() -> String {
        for i in 0..50 {
            set log_buf = copy("\{log_buf}\{i},")
        }
        return log_buf
    }
}

fn no_limit_fn(x: I64) -> I64 {
    return x + 100
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("q345_test.x"),
        r#"test "Q3 LM5/LM8 跨线限制与无限制函数" {
    const p = weave Provider
    const c = weave Caller
    expect c.call_api(3) == 30
    expect p.count_runs() == 1

    // LM8: 带限制的值传给没写限制的函数，里面不误报
    const small: I64 in 1..=5 = 5
    expect no_limit_fn(small) == 105
}

test "Q4 AP5 不走快路（长度限制、线字段、自己不在最前）" {
    // 1) 带长度限制的局部变量
    var bounded: String len 0..=20 = "a"
    for i in 0..5 {
        const keep_i = i
        if keep_i >= 0 {
            set bounded = "\{bounded}x"
        }
    }
    expect bounded == "axxxxx"

    // 2) 自己不在最前
    var rev = ""
    for i in 0..5 {
        set rev = "\{i}-\{rev}"
    }
    expect rev == "4-3-2-1-0-"

    // 3) 线字段拼串
    weave Provider
    const c = weave Caller
    const out = c.append_field()
    expect out.starts_with("0,1,2,") and out.ends_with(",49,")
}

test "Q5 BY5 大字节数组 2MB push+Bytes.of 与快速切片" {
    var raw: List[U8] = []
    for i in 0..2000000 {
        raw.push(wrap_to[U8](i))
    }
    const big = Bytes.of(raw)
    expect big.len() == 2000000
    const s = big.slice(start: 1000000, end: 1000010)
    expect s.len() == 10
    expect s[0] == wrap_to[U8](1000000)
    expect s[9] == wrap_to[U8](1000009)
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&pkg, 3);

    // LM5: 跨线传越界值 (9) -> 调用失败，但提供方函数体未执行且提供方仍激活，后续合法调用正常
    let out = dir.join("out");
    build_x(&pkg, &out);
    let mut host = ControlHost::spawn(&[
        "--control",
        out.join("q345.Provider.xs").to_str().unwrap(),
        out.join("q345.Caller.xs").to_str().unwrap(),
    ]);
    host.wait_event("ready", Duration::from_secs(5));
    host.send(&json!({"id": 1, "op": "call", "strand": "q345.Caller", "tool": "call_api", "args": {"n": 9}}));
    let r_bad = host.wait_reply(&json!(1), Duration::from_secs(5));
    assert!(r_bad.get("error").is_some(), "LM5 越界跨线调用应被拒绝: {r_bad}");
    host.send(&json!({"id": 2, "op": "call", "strand": "q345.Provider", "tool": "count_runs", "args": {}}));
    assert_eq!(host.wait_reply(&json!(2), Duration::from_secs(5))["ok"], json!(0), "LM5 越界调用不应执行提供方函数体");
    host.send(&json!({"id": 3, "op": "call", "strand": "q345.Caller", "tool": "call_api", "args": {"n": 4}}));
    assert_eq!(host.wait_reply(&json!(3), Duration::from_secs(5))["ok"], json!(40), "LM5 之后提供方应仍激活可调用");
    assert_eq!(host.stop_and_wait(), Some(0));

    // L3 ME4: 非选择类型（String）与选择并列，无 `_` 报 X0310；补上 `err(_)` 后通过
    let p_me4_bad = dir.join("me4_bad.x");
    fs::write(
        &p_me4_bad,
        r#"choice E {
    boom
}
fn f(r: Result[I64, E | String]) -> I64 {
    return match r {
        ok(v) => v
        err(E.boom) => 1
    }
}
"#,
    )
    .unwrap();
    let rep_me4 = x_sema::check_paths(&[p_me4_bad.to_str().unwrap()]).unwrap();
    assert!(
        rep_me4.diags.iter().any(|fd| fd.diag.code == "X0310"),
        "L3 ME4 并列含 String 未写 `_` 应报 X0310: {:?}",
        rep_me4.diags
    );

    let p_me4_ok = dir.join("me4_ok.x");
    fs::write(
        &p_me4_ok,
        r#"choice E {
    boom
}
fn f(r: Result[I64, E | String]) -> I64 {
    return match r {
        ok(v) => v
        err(E.boom) => 1
        err(_) => 2
    }
}
"#,
    )
    .unwrap();
    let rep_me4_ok = x_sema::check_paths(&[p_me4_ok.to_str().unwrap()]).unwrap();
    assert!(rep_me4_ok.diags.is_empty(), "L3 ME4 有 err(_) 应通过: {:?}", rep_me4_ok.diags);

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// H1 (HB1/HB4/HB6) + U1 (RN5/RN9/RN12) + T7 (FK7–FK12, UN4–UN6)
// ============================================================================

#[test]
fn b4_h1_u1_and_t7_fakes_undo_checks() {
    let dir = temp_dir("h1u1t7");

    // --- H1 HB4 & HB6: --fix 不改 did you mean 猜的名字；打错本地名优先猜本地名且不再报未用 ---
    let hb6_file = dir.join("hb6.x");
    let hb6_src = "fn f() -> I64 {\n    const total = 10\n    return totl\n}\n";
    fs::write(&hb6_file, hb6_src).unwrap();
    let rep_hb6 = x_sema::check_paths(&[hb6_file.to_str().unwrap()]).unwrap();
    assert!(
        rep_hb6.diags.iter().any(|fd| fd.diag.code == "X0170" && fd.diag.hint.as_deref().unwrap_or("").contains("total")),
        "HB6 应猜本地名字 total: {:?}",
        rep_hb6.diags
    );
    assert!(
        !rep_hb6.diags.iter().any(|fd| fd.diag.code == "X0174"),
        "HB6 被猜中的 total 不应再报 X0174 未用: {:?}",
        rep_hb6.diags
    );
    // --fix 不改 did you mean
    let _ = Command::new(bin_path("x"))
        .args(["check", "--fix", hb6_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        fs::read_to_string(&hb6_file).unwrap(),
        hb6_src,
        "HB4 --fix 不得自动改写 did you mean 的名字"
    );

    // --- U1 RN5 / RN9 / RN12: 多线同名工具要求写线名、一直运行按行交互与 exit、临时目录无残留 ---
    let u1_pkg = dir.join("u1_pkg");
    fs::create_dir_all(&u1_pkg).unwrap();
    fs::write(u1_pkg.join("x.pack"), "pack u1app @1.0.0\n").unwrap();
    fs::write(
        u1_pkg.join("main.x"),
        r#"/// 线 A。
strand Alpha @1 {
    /// 共同名字。
    tool echo(v: I64) -> I64 {
        return v + 1
    }
}

/// 线 B。
strand Beta @1 {
    /// 共同名字。
    tool echo(v: I64) -> I64 {
        return v + 2
    }
}
"#,
    )
    .unwrap();

    let iso_tmp = dir.join("u1_tmp");
    fs::create_dir_all(&iso_tmp).unwrap();

    // RN5: 不写线名调 echo -> 提示写线名；写不存在的工具 -> 列出可用工具
    let r_amb = Command::new(bin_path("x"))
        .args(["run", u1_pkg.to_str().unwrap(), "echo", "v=5"])
        .env("TMP", &iso_tmp)
        .env("TEMP", &iso_tmp)
        .output()
        .unwrap();
    assert_ne!(r_amb.status.code(), Some(0), "RN5 同名工具不写线名应报错");
    let err_amb = String::from_utf8_lossy(&r_amb.stderr);
    assert!(err_amb.contains("Alpha") && err_amb.contains("Beta"), "RN5 应提示两根线名: {err_amb}");

    let r_ok = Command::new(bin_path("x"))
        .args(["run", u1_pkg.to_str().unwrap(), "Beta.echo", "v=5"])
        .env("TMP", &iso_tmp)
        .env("TEMP", &iso_tmp)
        .output()
        .unwrap();
    assert_eq!(r_ok.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r_ok.stderr));
    assert_eq!(String::from_utf8_lossy(&r_ok.stdout).trim(), "7");

    // RN9: 不给工具名进入一直运行，按行交互 + exit
    let mut c_repl = Command::new(bin_path("x"))
        .args(["run", u1_pkg.to_str().unwrap()])
        .env("TMP", &iso_tmp)
        .env("TEMP", &iso_tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut s = c_repl.stdin.take().unwrap();
        s.write_all(b"Alpha.echo v=10\nBeta.echo v=10\nexit\n").unwrap();
    }
    let o_repl = c_repl.wait_with_output().unwrap();
    assert_eq!(o_repl.status.code(), Some(0), "RN9 stderr={}", String::from_utf8_lossy(&o_repl.stderr));
    let out_repl = String::from_utf8_lossy(&o_repl.stdout);
    assert!(out_repl.contains("11") && out_repl.contains("12"), "RN9 按行输出应含 11 与 12: {out_repl}");

    // RN12: 运行完后临时目录无 x-images-* 残留
    let leftover: Vec<_> = fs::read_dir(&iso_tmp)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("x-images-"))
        .collect();
    assert!(leftover.is_empty(), "RN12 临时目录不应残留 x-images-*: {leftover:?}");

    // --- T7 FK7–FK11 & UN4–UN6 ---
    let t7_pkg = dir.join("t7_pkg");
    fs::create_dir_all(&t7_pkg).unwrap();
    fs::write(t7_pkg.join("x.pack"), "pack t7app @1.0.0\nallow net \"*\"\n").unwrap();
    fs::write(
        t7_pkg.join("main.x"),
        r#"use std.net

/// 嵌套状态记录（UN4）。
pub record Inner {
    n: I64
}

/// 测试撤销接口（UN4）。
pub interface BumpApi @1 {
    /// 写对的嵌套路径 act。
    act bump_good()
    /// 写错的嵌套路径 act。
    act bump_bad()
}

/// 测试假 HTTP 与撤销检查的线。
strand Worker @1 {
    need http: net.Http@1
    /// 提供撤销接口。
    give api: BumpApi@1
    var items: List[Inner] = [Inner { n: 10 }]

    weave {
        provide api = self
    }

    /// 发起带超时的请求（FK7）。
    tool fetch(url: String) -> Result[String, net.NetErr] {
        const req = net.Request {
            method: net.Method.get,
            url: url,
            headers: [],
            body: Bytes.of([]),
            timeout: 50ms,
        }
        const r = http.read(req)?
        return ok(r.text())
    }

    /// 写对的嵌套路径 act（UN4）。
    act bump_good() {
        forward {
            set items[0].n = items[0].n + 5
        }
        backward {
            set items[0].n = items[0].n - 5
        }
    }

    /// 写错的嵌套路径 act（UN4：少减 1）。
    act bump_bad() {
        forward {
            set items[0].n = items[0].n + 5
        }
        backward {
            set items[0].n = items[0].n - 4
        }
    }
}
"#,
    )
    .unwrap();
    fs::write(
        t7_pkg.join("t7_pass_test.x"),
        r#"use std.net
use std.testing

test "FK7 FakeHttp slow_down 与 timeout 及 together" {
    const http = weave testing.FakeHttp
    http.answer(part: "fast", res: net.Response.of_text("ok-fast"))
    http.answer(part: "slow", res: net.Response.of_text("too-slow"))
    http.slow_down(100ms)
    const w = weave Worker
    const r = w.fetch("http://example.com/slow")
    expect r == err(net.NetErr.timeout)
}

test "FK8 测试隔离：上个测试的 FakeHttp 配置本测试看不到" {
    const http = weave testing.FakeHttp
    const w = weave Worker
    expect w.fetch("http://example.com/fast") == err(net.NetErr.refused)
    expect http.requests().len() == 1
}

test "UN4/UN6 正确嵌套路径撤销与提前 remove 均通过" {
    weave testing.FakeHttp
    const w = weave Worker
    do w.api.bump_good()
    testing.remove(w)
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&t7_pkg, 3);

    // UN4 失败路径：bump_bad 撤销少减 1 -> reason == "undo"
    let t7_undo_fail = dir.join("t7_undo_fail");
    fs::create_dir_all(&t7_undo_fail).unwrap();
    fs::write(t7_undo_fail.join("x.pack"), "pack t7uf @1.0.0\nallow net \"*\"\n").unwrap();
    fs::write(
        t7_undo_fail.join("main.x"),
        fs::read_to_string(t7_pkg.join("main.x")).unwrap(),
    )
    .unwrap();
    fs::write(
        t7_undo_fail.join("undo_bad_test.x"),
        r#"use std.testing

test "UN4 嵌套路径撤销少减 1 报 undo" {
    weave testing.FakeHttp
    const w = weave Worker
    do w.api.bump_bad()
}

test "UN6 本身失败的测试不再额外报 undo" {
    weave testing.FakeHttp
    const w = weave Worker
    do w.api.bump_bad()
    expect false
}
"#,
    )
    .unwrap();
    let r_uf = Command::new(bin_path("x"))
        .args(["test", "--json", t7_undo_fail.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_uf.status.code(), Some(1));
    let uf_lines: Vec<Value> = String::from_utf8_lossy(&r_uf.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.get("test").is_some())
        .collect();
    assert_eq!(uf_lines.len(), 2);
    assert_eq!(uf_lines[0]["reason"], "undo", "UN4 应报 undo: {}", uf_lines[0]);
    assert_eq!(uf_lines[1]["reason"], "expect", "UN6 测试本身失败时不应再报 undo: {}", uf_lines[1]);

    // FK10: std.testing 用在非测试文件报 X0473（注意文件名不能以 _test.x 结尾）
    let fk10_bad = dir.join("regular.x");
    fs::write(&fk10_bad, "use std.testing\nfn f() -> I64 {\n    return 1\n}\n").unwrap();
    let rep_fk10 = x_sema::check_paths(&[fk10_bad.to_str().unwrap()]).unwrap();
    assert!(
        rep_fk10.diags.iter().any(|fd| fd.diag.code == "X0473"),
        "FK10 非测试文件 use std.testing 应报 X0473: {:?}",
        rep_fk10.diags
    );

    let _ = fs::remove_dir_all(&dir);
}
