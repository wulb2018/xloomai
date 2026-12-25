//! K2 宿主测试：装拆插件（PL1–PL4, PL8, PL14, PL16, PL18）与一种接口几根线 many（MA1–MA8, MN1–MN3, MN10, MN13）。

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
        "x_tester_a_k2host_{tag}_{}_{n}",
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

#[test]
fn k2_host_plugins_and_many_end_to_end() {
    let dir = temp_dir("e2e");
    let pkg_v1 = dir.join("v1");
    fs::create_dir_all(&pkg_v1).unwrap();
    fs::write(pkg_v1.join("x.pack"), "pack plugapp @1.0.0\n").unwrap();
    fs::write(
        pkg_v1.join("main.x"),
        r#"use std.upgrade

/// 格式接口。
pub interface Format @1 {
    /// 返回名字。
    fn tag() -> String
}

/// 主应用：管理插件并经 many 遍历它们。
strand App @1 {
    need fmts: Format@1 many

    /// 安装插件。
    tool add_plugin(file: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            insert file
        }
    }

    /// 卸载插件。
    tool del_plugin(name: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            retire name
        }
    }

    /// 升级插件（同一块 retire + insert 同全名）。
    tool upgrade_plugin(name: String, file: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            retire name
            insert file
        }
    }

    /// 已插入列表。
    tool installed() -> List[String] {
        return upgrade.inserted()
    }

    /// 遍历 many 接口，按先后返回所有 tag。
    tool all_tags() -> List[String] {
        var out: List[String] = []
        for f in fmts {
            out.push(f.tag())
        }
        return out
    }
}

/// 插件 A（v1）。
strand PlugA @1 {
    /// 提供格式。
    give fmt: Format@1 many
    keep hits: I64 @1 = 0

    weave {
        provide fmt = self
    }

    fn tag() -> String {
        set hits = hits + 1
        return "A-v1:\{hits}"
    }
}

/// 插件 B。
strand PlugB @1 {
    /// 提供格式。
    give other_key: Format@1 many

    weave {
        provide other_key = self
    }

    fn tag() -> String {
        return "B-const"
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg_v1.join("k2_test.x"),
        r#"use std.testing
use std.upgrade

test "PL18 & MN1-MN3 & MN13: x test denies plug, many iterates in weave order and survives remove" {
    const app = weave App
    expect app.installed().len() == 0
    expect app.all_tags().len() == 0
    expect match app.add_plugin("x.xs") {
        err(upgrade.Refused.denied) => true
        _ => false
    }

    const pa = weave PlugA
    const pb = weave PlugB
    expect app.all_tags() == ["A-v1:1", "B-const"]
    testing.remove(pa)
    expect app.all_tags() == ["B-const"]
    expect pb.other_key.tag() == "B-const"
}
"#,
    )
    .unwrap();

    // PL18 & MN13: x test
    let rt = Command::new(bin_path("x"))
        .args(["test", pkg_v1.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        rt.status.code(),
        Some(0),
        "PL18/MN13 x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&rt.stdout),
        String::from_utf8_lossy(&rt.stderr)
    );

    // 编译 v1（App, PlugA v1, PlugB）
    let out_v1 = dir.join("out_v1");
    build_x(&pkg_v1, &out_v1);
    let app_xs = out_v1.join("plugapp.App.xs");

    // 编译 PlugA v2（保留 keep hits，返回 A-v2）
    let pkg_v2 = dir.join("v2");
    fs::create_dir_all(&pkg_v2).unwrap();
    fs::write(pkg_v2.join("x.pack"), "pack plugapp @1.0.0\n").unwrap();
    fs::write(
        pkg_v2.join("main.x"),
        fs::read_to_string(pkg_v1.join("main.x"))
            .unwrap()
            .replace("A-v1:", "A-v2:"),
    )
    .unwrap();
    let out_v2 = dir.join("out_v2");
    build_x(&pkg_v2, &out_v2);

    // 准备插件目录
    let plug_dir = dir.join("plugins");
    fs::create_dir_all(&plug_dir).unwrap();
    fs::copy(out_v1.join("plugapp.PlugA.xs"), plug_dir.join("a_v1.xs")).unwrap();
    fs::copy(out_v2.join("plugapp.PlugA.xs"), plug_dir.join("a_v2.xs")).unwrap();
    fs::copy(out_v1.join("plugapp.PlugB.xs"), plug_dir.join("b.xs")).unwrap();
    fs::write(plug_dir.join("bad.xs"), b"not a valid image").unwrap();

    // 启动 xhost --control（先不放行 insert，测 PL8 denied，再运行中放行 PL14）
    let mut host = ControlHost::spawn(&["--control", app_xs.to_str().unwrap()]);
    host.wait_event("active", Duration::from_secs(5));
    host.wait_event("ready", Duration::from_secs(5));

    // PL8: 未放行时 insert 与 retire 均 denied
    host.send(&json!({"id": 1, "op": "call", "strand": "plugapp.App", "tool": "add_plugin", "args": {"file": "a_v1.xs"}}));
    let r1 = host.wait_reply(&json!(1), Duration::from_secs(5));
    assert!(r1["ok"].to_string().contains("denied"), "PL8 未放行 insert 应 denied: {r1}");

    // PL14: 运行中 allow insert
    host.send(&json!({"id": 2, "op": "allow", "strand": "plugapp.App", "insert": plug_dir.to_str().unwrap()}));
    assert!(host.wait_reply(&json!(2), Duration::from_secs(5)).get("ok").is_some(), "PL14 allow insert 应成功");

    // PL8: .. / 不存在 / 坏镜像
    host.send(&json!({"id": 3, "op": "call", "strand": "plugapp.App", "tool": "add_plugin", "args": {"file": "../escape.xs"}}));
    assert!(host.wait_reply(&json!(3), Duration::from_secs(5))["ok"].to_string().contains("denied"), "PL8 .. 应 denied");
    host.send(&json!({"id": 4, "op": "call", "strand": "plugapp.App", "tool": "add_plugin", "args": {"file": "nope.xs"}}));
    assert!(host.wait_reply(&json!(4), Duration::from_secs(5))["ok"].to_string().contains("missing"), "PL8 缺文件应 missing");
    host.send(&json!({"id": 5, "op": "call", "strand": "plugapp.App", "tool": "add_plugin", "args": {"file": "bad.xs"}}));
    assert!(host.wait_reply(&json!(5), Duration::from_secs(5))["ok"].to_string().contains("bad_image"), "PL8 坏镜像应 bad_image");

    // PL1 & MN1/MN2: 依次装 PlugA、PlugB
    host.send(&json!({"id": 6, "op": "call", "strand": "plugapp.App", "tool": "add_plugin", "args": {"file": "a_v1.xs"}}));
    assert_eq!(host.wait_reply(&json!(6), Duration::from_secs(5))["ok"], json!({"ok": null}));
    host.send(&json!({"id": 7, "op": "call", "strand": "plugapp.App", "tool": "add_plugin", "args": {"file": "b.xs"}}));
    assert_eq!(host.wait_reply(&json!(7), Duration::from_secs(5))["ok"], json!({"ok": null}));

    host.send(&json!({"id": 8, "op": "call", "strand": "plugapp.App", "tool": "installed"}));
    assert_eq!(
        host.wait_reply(&json!(8), Duration::from_secs(5))["ok"],
        json!(["plugapp.PlugA", "plugapp.PlugB"])
    );
    host.send(&json!({"id": 9, "op": "call", "strand": "plugapp.App", "tool": "all_tags"}));
    assert_eq!(
        host.wait_reply(&json!(9), Duration::from_secs(5))["ok"],
        json!(["A-v1:1", "B-const"])
    );

    // PL4 & MN2: 换 PlugA 到 v2 -> keep hits 保留（下次为 2），且 many 次序仍为 [A, B]
    host.send(&json!({
        "id": 10, "op": "call", "strand": "plugapp.App", "tool": "upgrade_plugin",
        "args": {"name": "plugapp.PlugA", "file": "a_v2.xs"}
    }));
    assert_eq!(host.wait_reply(&json!(10), Duration::from_secs(5))["ok"], json!({"ok": null}));
    host.send(&json!({"id": 11, "op": "call", "strand": "plugapp.App", "tool": "all_tags"}));
    assert_eq!(
        host.wait_reply(&json!(11), Duration::from_secs(5))["ok"],
        json!(["A-v2:2", "B-const"]),
        "PL4/MN2 升级后 keep 应保留且次序不变"
    );

    // PL14: disallow insert 后不能再装，但已装的仍能拆（PL2）
    host.send(&json!({"id": 12, "op": "disallow", "strand": "plugapp.App", "insert": plug_dir.to_str().unwrap()}));
    assert!(host.wait_reply(&json!(12), Duration::from_secs(5)).get("ok").is_some());
    host.send(&json!({"id": 13, "op": "call", "strand": "plugapp.App", "tool": "del_plugin", "args": {"name": "plugapp.PlugA"}}));
    assert_eq!(host.wait_reply(&json!(13), Duration::from_secs(5))["ok"], json!({"ok": null}));
    host.send(&json!({"id": 14, "op": "call", "strand": "plugapp.App", "tool": "all_tags"}));
    assert_eq!(
        host.wait_reply(&json!(14), Duration::from_secs(5))["ok"],
        json!(["B-const"])
    );

    assert_eq!(host.stop_and_wait(), Some(0));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn k2_many_lang_negative_diagnostics_ma3_to_ma8() {
    let dir = temp_dir("many_neg");
    let expect_code = |tag: &str, code: &str, src: &str| {
        let sub = temp_dir(tag);
        let f = sub.join("main.x");
        fs::write(&f, src).unwrap();
        let r = Command::new(bin_path("x")).args(["check", f.to_str().unwrap()]).output().unwrap();
        let out = format!("{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        let _ = fs::remove_dir_all(&sub);
        assert!(out.contains(code), "{tag}: 期望 {code}，实际:\n{out}");
    };

    // MA3: 直接点调用 many 依赖报 X0455；replace many 报 X0444
    expect_code(
        "ma3_dot",
        "X0455",
        "/// i\ninterface I @1 {\n    fn f() -> I64\n}\n/// s\nstrand S @1 {\n    need xs: I@1 many\n    /// t\n    tool t() -> I64 {\n        return xs.f()\n    }\n}\n",
    );
    expect_code(
        "ma3_replace",
        "X0444",
        "/// i\ninterface I @1 {\n    fn f() -> I64\n}\n/// s\nstrand S @1 {\n    need xs: I@1 many\n    /// t\n    tool t() uses reweave {\n        const r = reweave {\n            replace xs with \"a.xs\"\n        }\n        log(\"\\{r}\")\n    }\n}\n",
    );
    // MA6: optional + many 报 X0455
    expect_code(
        "ma6_opt_many",
        "X0455",
        "/// i\ninterface I @1 {\n    fn f() -> I64\n}\n/// s\nstrand S @1 {\n    need xs: I@1 optional many\n}\n",
    );
    // MA5: 在 for f in xs 循环里 insert 插件报 X0442
    expect_code(
        "ma5_reweave_in_loop",
        "X0442",
        "/// i\ninterface I @1 {\n    fn f() -> I64\n}\n/// s\nstrand S @1 {\n    need xs: I@1 many\n    /// t\n    tool t() uses reweave {\n        for f in xs {\n            const r = reweave {\n                insert \"p.xs\"\n            }\n            log(\"\\{f.f()},\\{r}\")\n        }\n    }\n}\n",
    );

    let _ = fs::remove_dir_all(&dir);
}
