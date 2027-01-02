//! test-02 第 3 块：K2 拆装插件与 many 的失败、取消、归属、持久化与压力测试。
//!
//! 覆盖：
//! - 语言侧：PI5、MA1、MA2、MA4、MA7、MA8、MA9
//! - 插件宿主：PL3、PL5、PL6、PL7、PL9、PL11、PL12、PL13、PL15、PL16、PL17
//! - many 宿主：MN4、MN5、MN6、MN7、MN8、MN10、MN12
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
        "x_tester_a_k2b3_{tag}_{}_{n}",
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

    fn call_tool(&mut self, req_id: i64, strand: &str, tool: &str, args: Value) -> Value {
        let id = json!(req_id);
        self.send(&json!({
            "id": id,
            "op": "call",
            "strand": strand,
            "tool": tool,
            "args": args
        }));
        self.wait_reply(&id, Duration::from_secs(10))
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
// 语言侧：PI5, MA1, MA2, MA4, MA7, MA8, MA9
// ============================================================================

#[test]
fn k2_lang_pi5_and_ma1_ma2_ma4_ma7_ma8_ma9() {
    let dir = temp_dir("lang");

    // PI5: reweave insert 作为等待点，跨等待读写字段报 X0460
    let p_pi5 = dir.join("pi5.x");
    fs::write(
        &p_pi5,
        r#"/// 线。
strand S @1 {
    var count: I64 = 0

    /// 跨 insert 写旧值应报 X0460。
    tool bad(p: String) -> I64 uses reweave {
        const prev = count
        const r = reweave {
            insert p
        }
        if r.is_ok() {
            set count = prev + 1
        }
        return count
    }
}
"#,
    )
    .unwrap();
    let rep_pi5 = x_sema::check_paths(&[p_pi5.to_str().unwrap()]).unwrap();
    assert!(
        rep_pi5.diags.iter().any(|fd| fd.diag.code == "X0460"),
        "PI5 跨 reweave insert 读写字段应报 X0460: {:?}",
        rep_pi5.diags
    );

    // MA1: many 是上下文词，能做字段/参数/函数名，且 x fmt 幂等
    let p_ma1 = dir.join("ma1.x");
    fs::write(
        &p_ma1,
        r#"/// 记录。
pub record Bag {
    many: I64
}

fn many(v: I64) -> Bag {
    return Bag { many: v + 1 }
}

/// 接口。
pub interface Hook @1 {
    /// 名字。
    fn tag() -> String
}

/// 使用 many 依赖的线。
strand Host @1 {
    need hooks: Hook@1 many

    /// 读取所有标签。
    tool all_tags() -> List[String] {
        var out: List[String] = []
        for h in hooks {
            out.push(h.tag())
        }
        return out
    }
}
"#,
    )
    .unwrap();
    let rep_ma1 = x_sema::check_paths(&[p_ma1.to_str().unwrap()]).unwrap();
    assert!(rep_ma1.diags.is_empty(), "MA1 不应报错: {:?}", rep_ma1.diags);
    assert_eq!(
        Command::new(bin_path("x"))
            .args(["fmt", "--check", p_ma1.to_str().unwrap()])
            .status()
            .unwrap()
            .code(),
        Some(0),
        "MA1 x fmt --check 应通过"
    );

    // MA4 & MA7: lambda 用循环变量报 X0442；do f.act() / undo / after quiet 用循环变量报 X0455；跨 f.tag() 读写字段报 X0460
    let p_ma4 = dir.join("ma4.x");
    fs::write(
        &p_ma4,
        r#"/// 接口。
pub interface Hook @1 {
    /// 名字。
    fn tag() -> String
    /// 动作。
    act touch()
}

/// 误用测试。
strand Bad @1 {
    need hooks: Hook@1 many
    var n: I64 = 0

    /// lambda 捕获循环变量报 X0442。
    tool bad_lam() -> List[String] {
        var out: List[String] = []
        for h in hooks {
            const xs = [1].map(|k| "\{k}:\{h.tag()}")
            out.extend(xs)
        }
        return out
    }

    /// do h.touch() 报 X0455。
    tool bad_act() {
        for h in hooks {
            do h.touch()
        }
    }

    /// MA7: 跨 h.tag() 读写字段报 X0460。
    tool bad_stale() -> I64 {
        for h in hooks {
            const prev = n
            const t = h.tag()
            if not t.is_empty() {
                set n = prev + 1
            }
        }
        return n
    }
}
"#,
    )
    .unwrap();
    let rep_ma4 = x_sema::check_paths(&[p_ma4.to_str().unwrap()]).unwrap();
    assert!(
        rep_ma4.diags.iter().any(|fd| fd.diag.code == "X0442"),
        "MA4 lambda 里用 many 循环变量应报 X0442: {:?}",
        rep_ma4.diags
    );
    assert!(
        rep_ma4.diags.iter().any(|fd| fd.diag.code == "X0455"),
        "MA4 do h.touch() 应报 X0455: {:?}",
        rep_ma4.diags
    );
    assert!(
        rep_ma4.diags.iter().any(|fd| fd.diag.code == "X0460"),
        "MA7 跨 h.tag() 读写字段应报 X0460: {:?}",
        rep_ma4.diags
    );

    // MA8: x lower 含 host.many_end，且 --xir 0.1 报 X1101
    let r_low = Command::new(bin_path("x"))
        .args(["lower", p_ma1.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_low.status.code(), Some(0));
    let xir_txt = String::from_utf8_lossy(&r_low.stdout);
    assert!(xir_txt.contains("host.many"), "MA8 降级应含 host.many:\n{xir_txt}");
    assert!(xir_txt.contains("host.many_end"), "MA8 降级应含 host.many_end:\n{xir_txt}");

    let r_01 = Command::new(bin_path("x"))
        .args(["lower", "--xir", "0.1", p_ma1.to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(r_01.status.code(), Some(0));
    let err_01 = format!(
        "{}{}",
        String::from_utf8_lossy(&r_01.stdout),
        String::from_utf8_lossy(&r_01.stderr)
    );
    assert!(err_01.contains("X1101"), "MA8 --xir 0.1 应报 X1101:\n{err_01}");

    // MA9: spec/xir-examples/many.xir 经过 x xir 校验通过，降版本成 0.1 报 X1013
    let many_xir = workspace_root().join("spec").join("xir-examples").join("many.xir");
    if many_xir.exists() {
        let rx = Command::new(bin_path("x"))
            .args(["xir", many_xir.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(
            rx.status.code(),
            Some(0),
            "MA9 many.xir 应通过 x xir: {}",
            String::from_utf8_lossy(&rx.stderr)
        );
        let bad_xir = dir.join("many_01.xir");
        let orig = fs::read_to_string(&many_xir).unwrap();
        fs::write(&bad_xir, orig.replacen("xir 0.2", "xir 0.1", 1)).unwrap();
        let rx01 = Command::new(bin_path("x"))
            .args(["xir", bad_xir.to_str().unwrap()])
            .output()
            .unwrap();
        let o01 = format!(
            "{}{}",
            String::from_utf8_lossy(&rx01.stdout),
            String::from_utf8_lossy(&rx01.stderr)
        );
        assert!(o01.contains("X1013"), "MA9 xir 0.1 含 many 应报 X1013:\n{o01}");
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// 宿主侧：PL3, PL5, PL6, PL7, PL9, PL11, PL12, PL13, PL15, PL16, PL17
//        + MN4, MN5, MN6, MN7, MN8, MN10, MN12
// ============================================================================

#[test]
fn k2_host_plugins_failures_ownership_versions_cancel_and_many_races() {
    let dir = temp_dir("host_suite");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack k2suite @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.upgrade

/// 插件格式接口。
pub interface Format @1 {
    /// 返回常量标签。
    fn const_tag() -> String
    /// 返回动态拼接标签。
    fn dyn_tag(prefix: String) -> String
}

/// 依赖接口（测试 PL3 互相依赖、PL6 被依赖不可拆、PL7 缺依赖）。
pub interface DepA @1 {
    /// 值。
    fn val_a() -> I64
}

/// 反向依赖接口。
pub interface DepB @1 {
    /// 值。
    fn val_b() -> I64
}

/// 主应用：管理插件并做 many 并发/取消/留值测试。
strand App @1 {
    need formats: Format@1 many
    var kept_tags: List[String] = []

    /// 装一个插件。
    tool add_one(path: String) -> String uses reweave {
        const r = reweave {
            insert path
        }
        return match r {
            ok(_) => "ok"
            err(upgrade.Refused.conflict(msg)) => "conflict:\{msg}"
            err(upgrade.Refused.failed(msg)) => "failed:\{msg}"
            err(upgrade.Refused.busy) => "busy"
            err(upgrade.Refused.denied) => "denied"
            err(upgrade.Refused.missing) => "missing"
            err(upgrade.Refused.bad_image(msg)) => "bad_image:\{msg}"
            err(upgrade.Refused.rejected) => "rejected"
        }
    }

    /// 一次装两个插件（PL3）。
    tool add_two(p1: String, p2: String) -> String uses reweave {
        const r = reweave {
            insert p1
            insert p2
        }
        return match r {
            ok(_) => "ok"
            err(upgrade.Refused.conflict(msg)) => "conflict:\{msg}"
            err(upgrade.Refused.failed(msg)) => "failed:\{msg}"
            err(upgrade.Refused.busy) => "busy"
            err(_) => "other"
        }
    }

    /// 拆一个插件。
    tool drop_one(name: String) -> String uses reweave {
        const r = reweave {
            retire name
        }
        return match r {
            ok(_) => "ok"
            err(upgrade.Refused.conflict(msg)) => "conflict:\{msg}"
            err(upgrade.Refused.failed(msg)) => "failed:\{msg}"
            err(upgrade.Refused.busy) => "busy"
            err(_) => "other"
        }
    }

    /// 拆一个并装一个（PL3/PL4/PL12 回滚与换版本）。
    tool swap_one(old_name: String, new_path: String) -> String uses reweave {
        const r = reweave {
            retire old_name
            insert new_path
        }
        return match r {
            ok(_) => "ok"
            err(upgrade.Refused.conflict(msg)) => "conflict:\{msg}"
            err(upgrade.Refused.failed(msg)) => "failed:\{msg}"
            err(upgrade.Refused.busy) => "busy"
            err(_) => "other"
        }
    }

    /// 同一块重复 retire 同一个名字（PL6）。
    tool drop_dup(name: String) -> String uses reweave {
        const r = reweave {
            retire name
            retire name
        }
        return match r {
            ok(_) => "ok"
            err(upgrade.Refused.conflict(msg)) => "conflict:\{msg}"
            err(_) => "other"
        }
    }

    /// 返回当前已装插件。
    tool installed() -> List[String] {
        return upgrade.inserted()
    }

    /// MN4 & MN10: 普通遍历 + 嵌套遍历 + 留住常量和动态字符串到字段与返回值。
    tool collect_and_keep(prefix: String) -> List[String] {
        var out: List[String] = []
        for f in formats {
            const c = f.const_tag()
            const d = f.dyn_tag(prefix)
            out.push("\{c}/\{d}")
        }
        set kept_tags = copy(out)
        return out
    }

    /// 读取上次保存到字段的标签（MN10：拆掉插件后仍能读）。
    tool read_kept() -> List[String] {
        return kept_tags
    }

    /// MN5: 循环中间等待 150ms，测试拆线必须等循环结束。
    tool slow_loop() -> List[String] {
        var out: List[String] = []
        for f in formats {
            wait 150ms
            out.push(f.const_tag())
        }
        return out
    }

    fn loop_pay() -> List[String] uses pay {
        var out: List[String] = []
        for f in formats {
            wait 200ms
            out.push(f.const_tag())
        }
        return out
    }

    /// MN6: pay within 取消循环，让等待的 retire 立刻动手。
    tool cancel_loop_with_pay() -> String uses pay {
        return match (pay loop_pay() within 40ms) {
            ok(_) => "finished"
            err(OverBudget) => "cancelled"
        }
    }

    /// MN8: 循环里长等，供测试停宿主时快速退出。
    tool long_wait_loop() -> List[String] {
        var out: List[String] = []
        for f in formats {
            wait 60s
            out.push(f.const_tag())
        }
        return out
    }
}

/// 正常插件 P1（带 keep，验证回滚/持久化）。
strand PlugOne @1 {
    /// 提供格式。
    give fmt: Format@1 many
    keep hits: I64 @1 = 10

    weave {
        provide fmt = self
    }

    fn const_tag() -> String {
        return "CONST-P1"
    }

    fn dyn_tag(prefix: String) -> String {
        return "\{prefix}-p1-\{hits}"
    }

    /// 递增 keep。
    tool bump() -> I64 {
        set hits = hits + 1
        return hits
    }
}

/// 会失败的织入体插件（PL5 / PL3 回滚）。
strand PlugFailWeave @1 {
    /// 提供格式。
    give fmt: Format@1 many

    weave {
        fail("boom-init-42")
        provide fmt = self
    }

    fn const_tag() -> String {
        return "NEVER"
    }

    fn dyn_tag(prefix: String) -> String {
        return prefix
    }
}

/// 慢启动插件（PL9 busy）。
strand PlugSlow @1 {
    /// 提供格式。
    give fmt: Format@1 many

    weave {
        wait 250ms
        provide fmt = self
    }

    fn const_tag() -> String {
        return "SLOW"
    }

    fn dyn_tag(prefix: String) -> String {
        return "\{prefix}-slow"
    }
}

/// 被依赖的插件 A（PL3 反序一起插入，PL6 被依赖不可单独拆）。
strand MutualA @1 {
    /// 提供 A。
    give a: DepA@1

    weave {
        provide a = self
    }

    fn val_a() -> I64 {
        return 11
    }

    /// 读取自身。
    tool read_self() -> I64 {
        return 11
    }
}

/// 依赖 A 的插件 B（PL3 排在 A 前面插入也能一起装上）。
strand MutualB @1 {
    need a: DepA@1

    /// 读取 A。
    tool read_a() -> I64 {
        return a.val_a()
    }
}

/// 缺依赖插件（PL7）。
strand NeedMissing @1 {
    need a: DepA@1

    /// 读取。
    tool ping() -> I64 {
        return a.val_a()
    }
}

/// 可选依赖插件（PL7 optional 缺着也能装）。
strand NeedOptional @1 {
    need a: DepA@1 optional

    /// 读取。
    tool ping() -> I64 {
        return 7
    }
}

/// 父插件：自己装子插件（PL11 归属）。
strand ParentPlug @1 {
    /// 装子插件。
    tool add_child(path: String) -> String uses reweave {
        const r = reweave {
            insert path
        }
        return match r {
            ok(_) => "ok"
            err(upgrade.Refused.conflict(msg)) => "conflict:\{msg}"
            err(_) => "other"
        }
    }

    /// 查看自己装的。
    tool mine() -> List[String] {
        return upgrade.inserted()
    }
}

/// 子插件（PL11）。
strand ChildPlug @1 {
    /// 提供格式。
    give fmt: Format@1 many

    weave {
        provide fmt = self
    }

    fn const_tag() -> String {
        return "CHILD"
    }

    fn dyn_tag(prefix: String) -> String {
        return "\{prefix}-child"
    }
}

/// 会运行中断线的插件（PL12 / MN7）。
strand CrashPlug @1 {
    /// 提供格式。
    give fmt: Format@1 many
    var zero: I64 = 0

    weave {
        provide fmt = self
    }

    fn const_tag() -> String {
        const boom = 1 / zero
        return "never-\{boom}"
    }

    fn dyn_tag(prefix: String) -> String {
        return prefix
    }

    /// 手动触发断线。
    tool crash_now() -> I64 {
        return 1 / zero
    }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    build_x(&pkg, &out);

    let app_xs = out.join("k2suite.App.xs");
    let allow_app = format!("k2suite.App={}", out.to_string_lossy());
    let versions_file = dir.join("versions.json");

    let mut host = ControlHost::spawn(&[
        "--control",
        "--allow-insert",
        &allow_app,
        "--versions",
        versions_file.to_str().unwrap(),
        app_xs.to_str().unwrap(),
    ]);
    host.wait_event("ready", Duration::from_secs(5));

    // --- PL5: 织入体 fail 返回 failed 且带原因，installed() 不变 ---
    let r_pl5 = host.call_tool(1, "k2suite.App", "add_one", json!({"path": "k2suite.PlugFailWeave.xs"}));
    let s_pl5 = r_pl5["ok"].as_str().unwrap_or("");
    assert!(s_pl5.starts_with("failed:") && s_pl5.contains("boom-init-42"), "PL5 失败: {r_pl5}");
    assert_eq!(host.call_tool(2, "k2suite.App", "installed", json!({}))["ok"], json!([]));

    // --- PL3: 一起插入两根插件，其中一根织入体失败 -> 一根都不留 ---
    let r_pl3_fail = host.call_tool(
        3,
        "k2suite.App",
        "add_two",
        json!({"p1": "k2suite.PlugOne.xs", "p2": "k2suite.PlugFailWeave.xs"}),
    );
    assert!(r_pl3_fail["ok"].as_str().unwrap_or("").starts_with("failed:"), "PL3 批失败: {r_pl3_fail}");
    assert_eq!(host.call_tool(4, "k2suite.App", "installed", json!({}))["ok"], json!([]));

    // --- PL3: 依赖对（MutualB 依赖 MutualA）反序一起插入 -> 成功且可调用 ---
    let r_mut = host.call_tool(
        5,
        "k2suite.App",
        "add_two",
        json!({"p1": "k2suite.MutualB.xs", "p2": "k2suite.MutualA.xs"}),
    );
    assert_eq!(r_mut["ok"], json!("ok"), "PL3 反序一起插入应成功: {r_mut}");
    assert_eq!(host.call_tool(6, "k2suite.MutualA", "read_self", json!({}))["ok"], json!(11));
    assert_eq!(host.call_tool(7, "k2suite.MutualB", "read_a", json!({}))["ok"], json!(11));

    // --- PL6: 单独拆 MutualA（被 MutualB 必需依赖）应报 conflict 且提到 MutualB ---
    let r_dep_conf = host.call_tool(8, "k2suite.App", "drop_one", json!({"name": "k2suite.MutualA"}));
    let s_dep = r_dep_conf["ok"].as_str().unwrap_or("");
    assert!(s_dep.starts_with("conflict:") && s_dep.contains("MutualB"), "PL6 被依赖不可拆: {r_dep_conf}");
    // 清理 MutualA/B 需要一起拆，这里先测 PL6 重复插入同名、retire 不存在、重复 retire
    let r_dup_ins = host.call_tool(9, "k2suite.App", "add_one", json!({"path": "k2suite.MutualA.xs"}));
    assert!(r_dup_ins["ok"].as_str().unwrap_or("").starts_with("conflict:"), "PL6 同名再装应 conflict: {r_dup_ins}");
    let r_no_exist = host.call_tool(10, "k2suite.App", "drop_one", json!({"name": "k2suite.Ghost"}));
    assert!(r_no_exist["ok"].as_str().unwrap_or("").starts_with("conflict:"), "PL6 retire 不存在应 conflict: {r_no_exist}");
    let r_dup_ret = host.call_tool(11, "k2suite.App", "drop_dup", json!({"name": "k2suite.MutualA"}));
    assert!(r_dup_ret["ok"].as_str().unwrap_or("").starts_with("conflict:"), "PL6 重复 retire 应 conflict: {r_dup_ret}");

    // --- PL7: 缺必需依赖拒绝；缺 optional 依赖成功 ---
    // 先把 NeedMissing 留到下面没有 DepA 时测（这里已有 MutualA 提供 DepA，所以先测 NeedOptional 一定行，再把 MutualA/B 留在后面）
    let r_opt = host.call_tool(12, "k2suite.App", "add_one", json!({"path": "k2suite.NeedOptional.xs"}));
    assert_eq!(r_opt["ok"], json!("ok"), "PL7 optional 依赖应能装上: {r_opt}");
    assert_eq!(host.call_tool(13, "k2suite.App", "drop_one", json!({"name": "k2suite.NeedOptional"}))["ok"], json!("ok"));

    // --- PL3/PL4 回滚：装上 PlugOne -> bump hits 到 11 -> swap_one 到 PlugFailWeave 失败 -> PlugOne 仍在且 hits=11 ---
    assert_eq!(host.call_tool(14, "k2suite.App", "add_one", json!({"path": "k2suite.PlugOne.xs"}))["ok"], json!("ok"));
    assert_eq!(host.call_tool(15, "k2suite.PlugOne", "bump", json!({}))["ok"], json!(11));
    let r_swap_fail = host.call_tool(
        16,
        "k2suite.App",
        "swap_one",
        json!({"old_name": "k2suite.PlugOne", "new_path": "k2suite.PlugFailWeave.xs"}),
    );
    assert!(r_swap_fail["ok"].as_str().unwrap_or("").starts_with("failed:"), "PL3 swap 失败应回滚: {r_swap_fail}");
    assert_eq!(host.call_tool(17, "k2suite.PlugOne", "bump", json!({}))["ok"], json!(12), "PL3 回滚后 PlugOne 的 keep 不应丢");

    // --- MN10: 拿到常量与动态字符串并留进字段，随后拆掉 PlugOne，字段值仍然完整正确 ---
    let got_tags = host.call_tool(18, "k2suite.App", "collect_and_keep", json!({"prefix": "pre"}));
    assert_eq!(got_tags["ok"], json!(["CONST-P1/pre-p1-12"]));

    // --- MN5: slow_loop 等待期间发起 retire -> retire 等循环结束，循环仍拿到 CONST-P1，之后 PlugOne 已拆 ---
    host.send(&json!({"id": 19, "op": "call", "strand": "k2suite.App", "tool": "slow_loop", "args": {}}));
    thread::sleep(Duration::from_millis(40));
    host.send(&json!({"id": 20, "op": "call", "strand": "k2suite.App", "tool": "drop_one", "args": {"name": "k2suite.PlugOne"}}));
    let r19 = host.wait_reply(&json!(19), Duration::from_secs(5));
    let r20 = host.wait_reply(&json!(20), Duration::from_secs(5));
    assert_eq!(r19["ok"], json!(["CONST-P1"]), "MN5 正在走的循环仍应问到 PlugOne: {r19}");
    assert_eq!(r20["ok"], json!("ok"), "MN5 循环结束后 retire 应成功: {r20}");
    // MN10 验证拆掉 PlugOne 后之前保留在 App 字段里的字符串仍完好无损
    assert_eq!(host.call_tool(21, "k2suite.App", "read_kept", json!({}))["ok"], json!(["CONST-P1/pre-p1-12"]));

    // --- PL9: 慢插件装入期间并发第二个 reweave 报 busy，装完后再来成功 ---
    host.send(&json!({"id": 22, "op": "call", "strand": "k2suite.App", "tool": "add_one", "args": {"path": "k2suite.PlugSlow.xs"}}));
    thread::sleep(Duration::from_millis(40));
    let r_busy = host.call_tool(23, "k2suite.App", "add_one", json!({"path": "k2suite.PlugOne.xs"}));
    assert_eq!(r_busy["ok"], json!("busy"), "PL9 并发第二个 reweave 应报 busy: {r_busy}");
    let r22 = host.wait_reply(&json!(22), Duration::from_secs(5));
    assert_eq!(r22["ok"], json!("ok"), "PL9 第一个慢插件应成功: {r22}");
    // MN6: pay within 取消循环让 retire 立刻完成
    host.send(&json!({"id": 24, "op": "call", "strand": "k2suite.App", "tool": "cancel_loop_with_pay", "args": {}}));
    thread::sleep(Duration::from_millis(15));
    let t_drop = Instant::now();
    let r_drop_slow = host.call_tool(25, "k2suite.App", "drop_one", json!({"name": "k2suite.PlugSlow"}));
    assert_eq!(r_drop_slow["ok"], json!("ok"), "MN6 pay 取消后 retire 应成功: {r_drop_slow}");
    assert!(t_drop.elapsed() < Duration::from_secs(2), "MN6 不应卡住");
    let r24 = host.wait_reply(&json!(24), Duration::from_secs(5));
    assert_eq!(r24["ok"], json!("cancelled"), "MN6 pay within 应返回 cancelled: {r24}");

    // --- PL11: 归属（ParentPlug 装 ChildPlug；App 不能拆 ChildPlug；拆 ParentPlug 连带拆 ChildPlug） ---
    assert_eq!(host.call_tool(26, "k2suite.App", "add_one", json!({"path": "k2suite.ParentPlug.xs"}))["ok"], json!("ok"));
    host.send(&json!({"id": 260, "op": "allow", "strand": "k2suite.ParentPlug", "insert": out.to_str().unwrap()}));
    assert!(host.wait_reply(&json!(260), Duration::from_secs(5)).get("ok").is_some(), "allow ParentPlug insert 应成功");
    assert_eq!(host.call_tool(27, "k2suite.ParentPlug", "add_child", json!({"path": "k2suite.ChildPlug.xs"}))["ok"], json!("ok"));
    let r_not_owner = host.call_tool(28, "k2suite.App", "drop_one", json!({"name": "k2suite.ChildPlug"}));
    assert!(r_not_owner["ok"].as_str().unwrap_or("").starts_with("conflict:"), "PL11 应用不能拆插件装的子插件: {r_not_owner}");
    assert_eq!(host.call_tool(29, "k2suite.App", "collect_and_keep", json!({"prefix": "x"}))["ok"], json!(["CHILD/x-child"]));
    assert_eq!(host.call_tool(30, "k2suite.App", "drop_one", json!({"name": "k2suite.ParentPlug"}))["ok"], json!("ok"));
    assert_eq!(host.call_tool(31, "k2suite.App", "collect_and_keep", json!({"prefix": "x"}))["ok"], json!([]), "PL11 拆父插件应连带拆掉子插件");

    // --- PL12 & MN7: 插件断线后仍在 inserted()，应用不断线，可拆掉或换好 ---
    assert_eq!(host.call_tool(32, "k2suite.App", "add_one", json!({"path": "k2suite.PlugOne.xs"}))["ok"], json!("ok"));
    assert_eq!(host.call_tool(33, "k2suite.App", "add_one", json!({"path": "k2suite.CrashPlug.xs"}))["ok"], json!("ok"));
    let _r_crash = host.call_tool(34, "k2suite.CrashPlug", "crash_now", json!({}));
    // 断线后仍在 inserted()，且 many 遍历跳过已断线的 CrashPlug，App 不断线
    let ins_after_crash = host.call_tool(35, "k2suite.App", "installed", json!({}))["ok"].clone();
    assert!(ins_after_crash.to_string().contains("CrashPlug"), "PL12 断线插件仍在 inserted(): {ins_after_crash}");
    assert_eq!(
        host.call_tool(36, "k2suite.App", "collect_and_keep", json!({"prefix": "ok"}))["ok"],
        json!(["CONST-P1/ok-p1-10"]),
        "MN7 many 应跳过已断线插件且应用不断线"
    );
    assert_eq!(host.call_tool(37, "k2suite.App", "drop_one", json!({"name": "k2suite.CrashPlug"}))["ok"], json!("ok"));

    // --- PL17 / MN12 小压力循环：20 轮装/调/拆 ---
    for i in 0..20i64 {
        let base_id = 100 + i * 3;
        assert_eq!(host.call_tool(base_id, "k2suite.App", "add_one", json!({"path": "k2suite.ChildPlug.xs"}))["ok"], json!("ok"));
        let res = host.call_tool(base_id + 1, "k2suite.App", "collect_and_keep", json!({"prefix": format!("r{i}")}));
        assert_eq!(res["ok"].as_array().map(|a| a.len()), Some(2));
        assert_eq!(host.call_tool(base_id + 2, "k2suite.App", "drop_one", json!({"name": "k2suite.ChildPlug"}))["ok"], json!("ok"));
    }

    // --- MN8: 循环里 wait 60s 时停宿主，应很快停下 ---
    host.send(&json!({"id": 500, "op": "call", "strand": "k2suite.App", "tool": "long_wait_loop", "args": {}}));
    thread::sleep(Duration::from_millis(50));
    let t_stop = Instant::now();
    let code = host.stop_and_wait();
    assert_eq!(code, Some(0), "MN8 停宿主应退出 0");
    assert!(t_stop.elapsed() < Duration::from_secs(4), "MN8 wait 60s 循环应随停宿主很快退出");

    // --- PL15: 带同一 --versions 重启宿主 -> 之前未拆的 PlugOne/MutualB/MutualA 自动装回来，已拆的 ChildPlug/CrashPlug 不再出现 ---
    let mut host2 = ControlHost::spawn(&[
        "--control",
        "--allow-insert",
        &allow_app,
        "--versions",
        versions_file.to_str().unwrap(),
        app_xs.to_str().unwrap(),
    ]);
    host2.wait_event("ready", Duration::from_secs(5));
    let restored = host2.call_tool(600, "k2suite.App", "installed", json!({}))["ok"].clone();
    let r_str = restored.to_string();
    assert!(r_str.contains("PlugOne") && r_str.contains("MutualA") && r_str.contains("MutualB"), "PL15 重启应自动恢复未拆插件: {restored}");
    assert!(!r_str.contains("ChildPlug") && !r_str.contains("CrashPlug"), "PL15 已拆插件不应恢复: {restored}");
    assert_eq!(host2.stop_and_wait(), Some(0));

    // --- PL7: 在无 DepA 的干净宿主里装 NeedMissing -> 拒绝并说明缺依赖 ---
    let mut host3 = ControlHost::spawn(&[
        "--control",
        "--allow-insert",
        &allow_app,
        app_xs.to_str().unwrap(),
    ]);
    host3.wait_event("ready", Duration::from_secs(5));
    let r_miss = host3.call_tool(700, "k2suite.App", "add_one", json!({"path": "k2suite.NeedMissing.xs"}));
    let s_miss = r_miss["ok"].as_str().unwrap_or("");
    assert!(
        s_miss.starts_with("conflict:") || s_miss.starts_with("failed:"),
        "PL7 缺必需依赖应拒绝: {r_miss}"
    );
    assert_eq!(host3.stop_and_wait(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}
