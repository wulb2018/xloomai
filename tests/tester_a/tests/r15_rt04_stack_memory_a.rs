//! R15 rt-04 验收测试（tester_a）：
//! 统一线程栈（默认 16 MiB + --stack）与全线共享运行时内存上限（--memory），
//! 涵盖 A1–A7, A10, A12–A16（含撤销期间临时放开限额及撤销后恢复限额）。

use serde_json::{json, Value as JsonValue};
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
    let dir = std::env::temp_dir().join(format!("x_r15_rt04_a_{tag}_{pid}_{n}"));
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

// ============================================================================
// rt-04 A1, A2, A3, A7, A10, A13: 默认 16 MiB 栈、--stack 64m、入口覆盖与非法参数
// ============================================================================

#[test]
fn r15_rt04_stack_default_16m_override_exe_and_entrypoints() {
    let dir = temp_dir("stack");
    let exe_suffix = if cfg!(windows) { ".exe" } else { "" };

    // 1) 核心递归镜像 nest.x（A1, A2, A3）
    let nest_x = dir.join("nest.x");
    fs::write(
        &nest_x,
        r#"record One {
    next: List[One]
}

fn rec(n: I64) -> List[One] {
    if n <= 0 {
        return []
    }
    return [One { next: rec(n - 1) }]
}

/// 递归测试线。
strand Main @1 {
    /// 递归 n 层返回最外层列表长度（1）。
    tool go(n: I64) -> I64 {
        return rec(n).len()
    }
}
"#,
    )
    .unwrap();
    let nest_out = dir.join("nest_out");
    build_x(&nest_x, &nest_out);
    let nest_xs = nest_out.join("nest.Main.xs");

    // A1: 默认 16 MiB 跑 60,000 层返回 1
    let r_a1 = Command::new(bin_path("xhost"))
        .args([nest_xs.to_str().unwrap(), "--call-json", r#"1.go={"n":60000}"#])
        .output()
        .unwrap();
    assert_eq!(r_a1.status.code(), Some(0), "rt-04 A1 失败: {}", String::from_utf8_lossy(&r_a1.stderr));
    assert!(String::from_utf8_lossy(&r_a1.stdout).contains("= 1"));

    // A2: 200,000 层默认栈报带文件和行号的 stack overflow；加 --stack 64m 成功返回 1
    let r_a2_def = Command::new(bin_path("xhost"))
        .args([nest_xs.to_str().unwrap(), "--call-json", r#"1.go={"n":200000}"#])
        .output()
        .unwrap();
    assert_eq!(r_a2_def.status.code(), Some(1), "rt-04 A2 默认栈 200,000 应退出 1");
    let err_a2 = String::from_utf8_lossy(&r_a2_def.stderr);
    assert!(
        err_a2.contains("nest.x:") && err_a2.to_ascii_lowercase().contains("stack overflow"),
        "rt-04 A2 默认栈报错应带文件行号和 stack overflow: {err_a2}"
    );

    let r_a2_big = Command::new(bin_path("xhost"))
        .args([
            "--stack",
            "64m",
            nest_xs.to_str().unwrap(),
            "--call-json",
            r#"1.go={"n":200000}"#,
        ])
        .output()
        .unwrap();
    assert_eq!(r_a2_big.status.code(), Some(0), "rt-04 A2 --stack 64m 失败: {}", String::from_utf8_lossy(&r_a2_big.stderr));
    assert!(String::from_utf8_lossy(&r_a2_big.stdout).contains("= 1"));

    // A3 (--control): 60,000 层返回 ok=1
    let mut ctrl = ControlHost::spawn(&["--control", nest_xs.to_str().unwrap()]);
    ctrl.wait_event("ready", Duration::from_secs(5));
    ctrl.send(&json!({"id": 1, "op": "call", "strand": "nest.Main", "tool": "go", "args": {"n": 60000}}));
    let rep = ctrl.wait_reply(1, Duration::from_secs(15));
    assert_eq!(rep["ok"], json!(1), "rt-04 A3 --control 失败: {rep}");
    let (ec_ctrl, _) = ctrl.shutdown();
    assert_eq!(ec_ctrl, Some(0));

    // A3 (weave + 宿主换线): 织入时递归 60,000 层，旧线读 0，换线后读 1
    let w_v1 = dir.join("weave_v1.x");
    fs::write(
        &w_v1,
        "/// 织入测试线。\nstrand Main @1 {\n    var v: I64 = 0\n    /// 读值。\n    tool read() -> I64 {\n        return v\n    }\n}\n",
    )
    .unwrap();
    let w_v2 = dir.join("weave_v2.x");
    fs::write(
        &w_v2,
        r#"record One {
    next: List[One]
}
fn rec(n: I64) -> List[One] {
    if n <= 0 {
        return []
    }
    return [One { next: rec(n - 1) }]
}
/// 织入测试线。
strand Main @1 {
    var v: I64 = 0
    weave {
        set v = rec(60000).len()
    }
    /// 读值。
    tool read() -> I64 {
        return v
    }
}
"#,
    )
    .unwrap();
    let w1_out = dir.join("w1_out");
    let w2_out = dir.join("w2_out");
    build_x(&w_v1, &w1_out);
    build_x(&w_v2, &w2_out);
    let r_rep = Command::new(bin_path("xhost"))
        .args([
            w1_out.join("weave_v1.Main.xs").to_str().unwrap(),
            "--call-json",
            "1.read={}",
            "--replace",
            "1",
            w2_out.join("weave_v2.Main.xs").to_str().unwrap(),
            "--call-json",
            "1.read={}",
        ])
        .output()
        .unwrap();
    assert_eq!(r_rep.status.code(), Some(0), "rt-04 A3 weave/replace 失败: {}", String::from_utf8_lossy(&r_rep.stderr));
    let out_rep = String::from_utf8_lossy(&r_rep.stdout);
    assert!(out_rep.contains("= 0") && out_rep.contains("= 1"), "rt-04 A3 replace 输出不对: {out_rep}");

    // A3 (together + 跨线调用): 两个分支各递归 60,000 层返回 2，跨线返回 1
    let grp_x = dir.join("grouped.x");
    fs::write(
        &grp_x,
        r#"record One {
    next: List[One]
}
fn rec(n: I64) -> List[One] {
    if n <= 0 {
        return []
    }
    return [One { next: rec(n - 1) }]
}
/// 工作接口。
pub interface Worker @1 {
    /// 递归。
    fn dive(n: I64) -> I64
}
/// 工作线。
strand Other @1 {
    /// 提供工作接口。
    give w: Worker@1
    weave {
        provide w = self
    }
    fn dive(n: I64) -> I64 {
        return rec(n).len()
    }
}
/// 调用线。
strand Caller @1 {
    need w: Worker@1
    /// 跨线单次递归 60,000 层。
    tool once() -> I64 {
        return w.dive(60000)
    }
    /// together 双分支各递归 60,000 层。
    tool twice() -> I64 {
        const pair = together {
            a: w.dive(60000)
            b: rec(60000).len()
        }
        return pair.a + pair.b
    }
}
"#,
    )
    .unwrap();
    let grp_out = dir.join("grp_out");
    build_x(&grp_x, &grp_out);
    let r_grp = Command::new(bin_path("xhost"))
        .args([
            grp_out.join("grouped.Caller.xs").to_str().unwrap(),
            grp_out.join("grouped.Other.xs").to_str().unwrap(),
            "--call-json",
            "1.once={}",
            "--call-json",
            "1.twice={}",
        ])
        .output()
        .unwrap();
    assert_eq!(r_grp.status.code(), Some(0), "rt-04 A3 together/cross 失败: {}", String::from_utf8_lossy(&r_grp.stderr));
    let out_grp = String::from_utf8_lossy(&r_grp.stdout);
    assert!(out_grp.contains("1.once = 1") && out_grp.contains("1.twice = 2"), "rt-04 A3 together/cross 输出不对: {out_grp}");

    // A3 (x test): 60,000 层单测通过
    let test_file = dir.join("rec_test.x");
    fs::write(
        &test_file,
        r#"record One {
    next: List[One]
}
fn rec(n: I64) -> List[One] {
    if n <= 0 {
        return []
    }
    return [One { next: rec(n - 1) }]
}
test "default 16 MiB handles 60000" {
    expect rec(60000).len() == 1
}
"#,
    )
    .unwrap();
    let r_xt = Command::new(bin_path("x")).args(["test", test_file.to_str().unwrap()]).output().unwrap();
    assert_eq!(r_xt.status.code(), Some(0), "rt-04 A3 x test 失败:\n{}{}", String::from_utf8_lossy(&r_xt.stdout), String::from_utf8_lossy(&r_xt.stderr));

    // A3 (命令行程序) + A10 (x build --exe --stack 64m 忽略运行时 --stack 1m)
    let stand_pkg = dir.join("stand_pkg");
    fs::create_dir_all(&stand_pkg).unwrap();
    fs::write(stand_pkg.join("x.pack"), "pack standapp @1.0.0\nstart Main.main\n").unwrap();
    fs::write(
        stand_pkg.join("main.x"),
        r#"record One {
    next: List[One]
}
fn rec(n: I64) -> List[One] {
    if n <= 0 {
        return []
    }
    return [One { next: rec(n - 1) }]
}
/// 命令行入口线。
strand Main @1 {
    /// 参数含 deep 时递归 200,000 层，否则 60,000 层。
    tool main(args: List[String]) -> I64 {
        const depth = if args.len() > 0 and args[0] == "deep" { 200000 } else { 60000 }
        return rec(depth).len() - 1
    }
}
"#,
    )
    .unwrap();
    let r_cli60 = Command::new(bin_path("x"))
        .args(["run", stand_pkg.to_str().unwrap(), "--"])
        .output()
        .unwrap();
    assert_eq!(r_cli60.status.code(), Some(0), "rt-04 A3 CLI 60,000 失败: {}", String::from_utf8_lossy(&r_cli60.stderr));

    let r_cli200 = Command::new(bin_path("x"))
        .args(["run", stand_pkg.to_str().unwrap(), "--stack", "64m", "--", "deep"])
        .output()
        .unwrap();
    assert_eq!(r_cli200.status.code(), Some(0), "rt-04 A10 x run --stack 64m 失败: {}", String::from_utf8_lossy(&r_cli200.stderr));

    let app_exe = dir.join("exe_out").join(format!("standapp{exe_suffix}"));
    fs::create_dir_all(app_exe.parent().unwrap()).unwrap();
    let r_bexe = Command::new(bin_path("x"))
        .args([
            "build",
            stand_pkg.to_str().unwrap(),
            "--exe",
            app_exe.to_str().unwrap(),
            "--stack",
            "64m",
        ])
        .output()
        .unwrap();
    assert_eq!(r_bexe.status.code(), Some(0), "rt-04 A10 x build --exe --stack 64m 失败: {}", String::from_utf8_lossy(&r_bexe.stderr));
    // 运行时传入 --stack 1m 只能到达用户程序，不能覆盖打包时的 64m！
    let r_run_exe = Command::new(&app_exe).args(["deep", "--stack", "1m"]).output().unwrap();
    assert_eq!(
        r_run_exe.status.code(),
        Some(0),
        "rt-04 A10 独立程序不应被运行参数 --stack 1m 覆盖: {}",
        String::from_utf8_lossy(&r_run_exe.stderr)
    );

    // A7 & A13: 非法 --stack 与 --memory 在 xhost / x run / x build --exe 均退出 2 且报准确首行
    let stack_msg = "--stack needs a size from 1m to 1g, such as 64m";
    let mem_msg = "--memory needs a size of at least 1m, such as 512m";
    let bad_cases: &[(&[&str], &str)] = &[
        (&["--stack", "10"], stack_msg),
        (&["--stack", "2g"], stack_msg),
        (&["--stack", "64M"], stack_msg),
        (&["--stack", "-2m"], stack_msg),
        (&["--stack", "+2m"], stack_msg),
        (&["--stack", " 1m"], stack_msg),
        (&["--stack", "1.0m"], stack_msg),
        (&["--stack"], stack_msg),
        (&["--memory", "1k"], mem_msg),
        (&["--memory", "18446744073709551615g"], mem_msg),
        (&["--memory"], mem_msg),
    ];
    for (idx, (flags, want)) in bad_cases.iter().enumerate() {
        // xhost
        let mut h_args: Vec<&str> = flags.to_vec();
        h_args.push(nest_xs.to_str().unwrap());
        let rh = Command::new(bin_path("xhost")).args(&h_args).output().unwrap();
        assert_eq!(rh.status.code(), Some(2), "rt-04 A7 xhost {flags:?} 应退出 2");
        assert!(
            String::from_utf8_lossy(&rh.stderr).contains(want),
            "rt-04 A7 xhost {flags:?} 报错不对: {}",
            String::from_utf8_lossy(&rh.stderr)
        );

        // x run
        let mut r_args = vec!["run", stand_pkg.to_str().unwrap()];
        r_args.extend_from_slice(flags);
        let rr = Command::new(bin_path("x")).args(&r_args).output().unwrap();
        assert_eq!(rr.status.code(), Some(2), "rt-04 A7 x run {flags:?} 应退出 2");
        assert!(
            String::from_utf8_lossy(&rr.stderr).contains(want),
            "rt-04 A7 x run {flags:?} 报错不对: {}",
            String::from_utf8_lossy(&rr.stderr)
        );

        // A13: x build --exe（不应产出文件）
        let nonexistent_out = dir.join(format!("should_not_exist_{idx}{exe_suffix}"));
        let mut b_args = vec![
            "build",
            stand_pkg.to_str().unwrap(),
            "--exe",
            nonexistent_out.to_str().unwrap(),
        ];
        b_args.extend_from_slice(flags);
        let rb = Command::new(bin_path("x")).args(&b_args).output().unwrap();
        assert_eq!(rb.status.code(), Some(2), "rt-04 A13 x build --exe {flags:?} 应退出 2");
        assert!(
            String::from_utf8_lossy(&rb.stderr).contains(want),
            "rt-04 A13 x build --exe {flags:?} 报错不对: {}",
            String::from_utf8_lossy(&rb.stderr)
        );
        assert!(!nonexistent_out.exists(), "rt-04 A13 失败构建不应产出文件");
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// rt-04 A4, A5, A6, A12, A14, A15, A16: --memory 64m 共享限额、keep 存盘与撤销豁免/恢复
// ============================================================================

#[test]
fn r15_rt04_memory_limit_keep_state_and_undo_a14_to_a16() {
    let dir = temp_dir("memory");

    // 1) A4, A5, A6: grow.x + nest.x
    let grow_x = dir.join("grow.x");
    fs::write(
        &grow_x,
        r#"/// 大列表内存测试线。
strand Main @1 {
    /// 循环追加 n 份 65,536 字节文本。
    tool grow(n: I64) -> I64 {
        var chunk = "a"
        for _ in 0..16 {
            set chunk = "\{chunk}\{chunk}"
        }
        var xs: List[String] = []
        for _ in 0..n {
            xs.push(copy(chunk))
        }
        return xs.len()
    }
}
"#,
    )
    .unwrap();
    let nest_x = dir.join("nest.x");
    fs::write(
        &nest_x,
        r#"record One {
    next: List[One]
}
fn rec(n: I64) -> List[One] {
    if n <= 0 {
        return []
    }
    return [One { next: rec(n - 1) }]
}
/// 健康递归线。
strand Main @1 {
    /// 递归 n 层返回 1。
    tool go(n: I64) -> I64 {
        return rec(n).len()
    }
}
"#,
    )
    .unwrap();
    let grow_out = dir.join("grow_out");
    let nest_out = dir.join("nest_out");
    build_x(&grow_x, &grow_out);
    build_x(&nest_x, &nest_out);
    let grow_xs = grow_out.join("grow.Main.xs");
    let nest_xs = nest_out.join("nest.Main.xs");

    // A4 + A5: --memory 64m 下 grow(1200) 断线并报精准文字，随后同进程 nest.Main.go(60000) 返回 1
    let mut host = ControlHost::spawn(&[
        "--control",
        "--memory",
        "64m",
        grow_xs.to_str().unwrap(),
        nest_xs.to_str().unwrap(),
    ]);
    host.wait_event("ready", Duration::from_secs(5));
    host.send(&json!({"id": 1, "op": "call", "strand": "grow.Main", "tool": "grow", "args": {"n": 1200}}));
    let rep1 = host.wait_reply(1, Duration::from_secs(15));
    assert!(rep1.get("error").is_some(), "rt-04 A4 grow(1200) 在 64m 下应失败: {rep1}");
    host.send(&json!({"id": 2, "op": "call", "strand": "nest.Main", "tool": "go", "args": {"n": 60000}}));
    let rep2 = host.wait_reply(2, Duration::from_secs(15));
    assert_eq!(rep2["ok"], json!(1), "rt-04 A5 断线后另一根线应正常分配返回 1: {rep2}");
    let (_, stderr_a4) = host.shutdown();
    let want_oom = "the strand is out of memory: all strands together may use 64 MiB (--memory)";
    assert!(
        stderr_a4.contains(want_oom) || rep1.to_string().contains(want_oom),
        "rt-04 A4 报错文字不符:\nrep1={rep1}\nstderr={stderr_a4}"
    );

    // A6: 去掉 --memory 后 grow(1200) 正常返回 1200
    let r_a6 = Command::new(bin_path("xhost"))
        .args([grow_xs.to_str().unwrap(), "--call-json", r#"1.grow={"n":1200}"#])
        .output()
        .unwrap();
    assert_eq!(r_a6.status.code(), Some(0), "rt-04 A6 无上限应通过: {}", String::from_utf8_lossy(&r_a6.stderr));
    assert!(String::from_utf8_lossy(&r_a6.stdout).contains("= 1200"));

    // 2) A12: --memory 64m + --state 保存 40 * 1,000,000 字节 keep 数据并重启读回
    let save_x = dir.join("save.x");
    fs::write(
        &save_x,
        r#"/// 存盘测试线。
strand Main @1 {
    keep items: List[String] @1 = []

    /// 追加一条文本并返回条数。
    tool add(s: String) -> I64 {
        items.push(copy(s))
        return items.len()
    }

    /// 返回已存条数。
    tool count() -> I64 {
        return items.len()
    }

    /// 核对指定条的长度与首字符。
    tool check_item(pos: I64) -> I64 {
        return items[pos].len()
    }
}
"#,
    )
    .unwrap();
    let save_out = dir.join("save_out");
    build_x(&save_x, &save_out);
    let save_xs = save_out.join("save.Main.xs");
    let state_dir = dir.join("state_a12");
    fs::create_dir_all(&state_dir).unwrap();

    let mut sh1 = ControlHost::spawn(&[
        "--control",
        "--memory",
        "64m",
        "--state",
        state_dir.to_str().unwrap(),
        save_xs.to_str().unwrap(),
    ]);
    sh1.wait_event("ready", Duration::from_secs(5));
    let payload_1m = "x".repeat(1_000_000);
    for i in 1..=40i64 {
        sh1.send(&json!({"id": i, "op": "call", "strand": "save.Main", "tool": "add", "args": {"s": payload_1m}}));
        let rep = sh1.wait_reply(i, Duration::from_secs(10));
        assert_eq!(rep["ok"], json!(i), "rt-04 A12 第 {i} 次追加失败: {rep}");
    }
    let (ec_s1, err_s1) = sh1.shutdown();
    assert_eq!(ec_s1, Some(0), "rt-04 A12 退出存盘失败: {err_s1}");

    let mut sh2 = ControlHost::spawn(&[
        "--control",
        "--memory",
        "64m",
        "--state",
        state_dir.to_str().unwrap(),
        save_xs.to_str().unwrap(),
    ]);
    sh2.wait_event("ready", Duration::from_secs(5));
    sh2.send(&json!({"id": 1, "op": "call", "strand": "save.Main", "tool": "count", "args": {}}));
    assert_eq!(sh2.wait_reply(1, Duration::from_secs(10))["ok"], json!(40), "rt-04 A12 重启后条数应为 40");
    sh2.send(&json!({"id": 2, "op": "call", "strand": "save.Main", "tool": "check_item", "args": {"pos": 39}}));
    assert_eq!(sh2.wait_reply(2, Duration::from_secs(10))["ok"], json!(1_000_000), "rt-04 A12 第 40 条长度不对");
    let (ec_s2, _) = sh2.shutdown();
    assert_eq!(ec_s2, Some(0));

    // 3) A14 & A16: 跨线 act 的 backward 在 64 MiB 满载时能完成，且之后恢复 64 MiB 限额
    let mem_x = dir.join("mem.x");
    fs::write(
        &mem_x,
        r#"fn block(n: I64) -> List[I64] {
    var xs: List[I64] = []
    for i in 0..n {
        xs.push(i)
    }
    return xs
}

/// 账本接口。
pub interface Ledger @1 {
    /// 增减计数。
    act bump(delta: I64) -> I64
}

/// 提供方线：backward 先造 50,000 项列表再扣回计数；另有 burst 测撤销后恢复限额。
strand Count @1 {
    var value: I64 = 0
    /// 提供账本。
    give ledger: Ledger@1

    weave {
        provide ledger = self
    }

    act bump(delta: I64) -> I64 {
        forward {
            set value = value + delta
            return value
        }
        backward {
            const tmp = block(50000)
            if tmp.len() == 50000 {
                set value = value - delta
            }
        }
    }

    /// 读当前计数。
    tool now() -> I64 {
        return value
    }

    /// A16: 撤销后再分配直到超限。
    tool burst(n: I64) -> I64 {
        var chunks: List[List[I64]] = []
        for _ in 0..n {
            chunks.push(block(10000))
        }
        return chunks.len()
    }
}

/// 消耗内存并触发跨线撤销的调用线。
strand Greedy @1 {
    need ledger: Ledger@1
    var stash: List[List[I64]] = []

    /// 把大列表存到线字段直到超限（A14 state）。
    tool state_oom(n: I64) -> I64 {
        const bumped = do ledger.bump(5)
        for _ in 0..n {
            stash.push(copy(block(10000)))
        }
        return stash.len() + bumped
    }

    /// 把大列表存到局部变量直到超限（A14 local）。
    tool local_oom(n: I64) -> I64 {
        const bumped = do ledger.bump(5)
        var local: List[List[I64]] = []
        for _ in 0..n {
            local.push(block(10000))
        }
        return local.len() + bumped
    }
}
"#,
    )
    .unwrap();
    let mem_out = dir.join("mem_out");
    build_x(&mem_x, &mem_out);
    let count_xs = mem_out.join("mem.Count.xs");
    let greedy_xs = mem_out.join("mem.Greedy.xs");

    for tool_name in ["state_oom", "local_oom"] {
        let mut h = ControlHost::spawn(&[
            "--control",
            "--memory",
            "64m",
            count_xs.to_str().unwrap(),
            greedy_xs.to_str().unwrap(),
        ]);
        h.wait_event("ready", Duration::from_secs(5));

        h.send(&json!({"id": 1, "op": "call", "strand": "mem.Count", "tool": "now", "args": {}}));
        assert_eq!(h.wait_reply(1, Duration::from_secs(5))["ok"], json!(0));

        h.send(&json!({"id": 2, "op": "call", "strand": "mem.Greedy", "tool": tool_name, "args": {"n": 2000}}));
        let r_oom = h.wait_reply(2, Duration::from_secs(20));
        assert!(r_oom.get("error").is_some(), "rt-04 A14 {tool_name} 应超限失败: {r_oom}");

        // A14: Count 未连带断开且 backward 已将计数回滚到 0
        h.send(&json!({"id": 3, "op": "call", "strand": "mem.Count", "tool": "now", "args": {}}));
        assert_eq!(
            h.wait_reply(3, Duration::from_secs(10))["ok"],
            json!(0),
            "rt-04 A14 {tool_name} 撤销后 Count.now 必须为 0"
        );

        // A16: 撤销后 64 MiB 限额必须恢复，让 Count.burst 超限
        h.send(&json!({"id": 4, "op": "call", "strand": "mem.Count", "tool": "burst", "args": {"n": 2000}}));
        let r_burst = h.wait_reply(4, Duration::from_secs(20));
        assert!(r_burst.get("error").is_some(), "rt-04 A16 {tool_name} 撤销后 Count.burst 应触顶失败: {r_burst}");

        let (_, stderr_txt) = h.shutdown();
        assert!(
            !stderr_txt.contains("was not finished"),
            "rt-04 A14 {tool_name} 不应出现 was not finished:\n{stderr_txt}"
        );
        assert!(
            stderr_txt.contains(want_oom) || r_burst.to_string().contains(want_oom),
            "rt-04 A16 {tool_name} Count.burst 应报 64 MiB 超限:\nrep={r_burst}\nstderr={stderr_txt}"
        );
    }

    // 4) A15: 线内 do mark() undo reset() 在满载超限时能造 125,000 项列表并完成撤销
    let defer_x = dir.join("defer_undo.x");
    fs::write(
        &defer_x,
        r#"fn block(n: I64) -> List[I64] {
    var xs: List[I64] = []
    for i in 0..n {
        xs.push(i)
    }
    return xs
}

/// 线内撤销内存测试线。
strand Runner @1 {
    var action: I64 = 0
    var stash: List[List[I64]] = []

    fn mark() {
        set action = 1
    }

    fn reset() {
        const tmp = block(125000)
        if tmp.len() == 125000 {
            set action = 0
        }
        log("undo-finished: rows=\{tmp.len()} action=\{action}")
    }

    /// 字段存大列表触发 OOM 后执行 undo。
    tool state_oom(n: I64) -> I64 {
        do mark() undo reset()
        for _ in 0..n {
            stash.push(copy(block(10000)))
        }
        return stash.len()
    }

    /// 局部变量存大列表触发 OOM 后执行 undo。
    tool local_oom(n: I64) -> I64 {
        do mark() undo reset()
        var local: List[List[I64]] = []
        for _ in 0..n {
            local.push(block(10000))
        }
        return local.len()
    }
}
"#,
    )
    .unwrap();
    let defer_out = dir.join("defer_out");
    build_x(&defer_x, &defer_out);
    let runner_xs = defer_out.join("defer_undo.Runner.xs");

    for tool_name in ["state_oom", "local_oom"] {
        let r = Command::new(bin_path("xhost"))
            .args([
                "--memory",
                "64m",
                runner_xs.to_str().unwrap(),
                "--call-json",
                &format!("1.{tool_name}={{\"n\":2000}}"),
            ])
            .output()
            .unwrap();
        assert_ne!(r.status.code(), Some(0), "rt-04 A15 {tool_name} 应超限断线");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&r.stdout),
            String::from_utf8_lossy(&r.stderr)
        );
        assert!(
            combined.contains("undo-finished: rows=125000 action=0"),
            "rt-04 A15 {tool_name} 线内 undo 应完整跑完并打印结果:\n{combined}"
        );
        assert!(
            !combined.contains("was not finished"),
            "rt-04 A15 {tool_name} 不应报 was not finished:\n{combined}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
